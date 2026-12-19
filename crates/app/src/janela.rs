//! Tamanho, posição e "maximizada" da janela, guardados em `janela.json` na pasta de dados.
//!
//! Substitui o `tauri-plugin-window-state`, que sempre grava em `app_config_dir()`. No macOS essa
//! pasta é `br.emissor-nfe.app`, que o Finder trata como pacote de aplicativo: mesmo depois de a
//! pasta de dados passar a `br.emissor-nfe` (`pasta_dados`), o plugin a recriava só para guardar
//! o tamanho da janela. Na primeira execução, o arquivo do plugin é convertido, apagado, e a pasta
//! antiga sai se ficou vazia.
//!
//! A lógica fica aqui, sem a janela, para os testes rodarem sem ela; `main.rs` só lê e aplica.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Arquivo do estado da janela, na pasta de dados.
pub const ARQUIVO: &str = "janela.json";

/// Arquivo que o `tauri-plugin-window-state` gravava em `app_config_dir()`.
pub const ARQUIVO_DO_PLUGIN: &str = ".window-state.json";

/// Rótulo da janela principal em `tauri.conf.json`.
const JANELA_PRINCIPAL: &str = "main";

/// Estado da janela em pixels físicos: tamanho interno e posição externa (o que o Tauri aplica com
/// `set_size` e `set_position`). Tamanho e posição são os de antes de maximizar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoJanela {
    pub largura: u32,
    pub altura: u32,
    pub x: i32,
    pub y: i32,
    pub maximizada: bool,
}

/// Área de um monitor em pixels físicos.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub largura: u32,
    pub altura: u32,
}

impl EstadoJanela {
    /// Se algum canto da janela cai num dos monitores. Se não cair (monitor desconectado), a
    /// posição é ignorada e a janela abre centralizada, para não ficar fora da tela.
    pub fn visivel_em(&self, monitores: &[Area]) -> bool {
        let (largura, altura) = (i64::from(self.largura), i64::from(self.altura));
        let (x, y) = (i64::from(self.x), i64::from(self.y));
        let cantos = [(x, y), (x + largura, y), (x, y + altura), (x + largura, y + altura)];
        monitores.iter().any(|m| {
            let (esquerda, topo) = (i64::from(m.x), i64::from(m.y));
            let (direita, base) = (esquerda + i64::from(m.largura), topo + i64::from(m.altura));
            cantos
                .iter()
                .any(|&(cx, cy)| cx >= esquerda && cx < direita && cy >= topo && cy < base)
        })
    }
}

/// Lê `janela.json` da pasta de dados. Arquivo ausente, ilegível ou com tamanho zero vale como
/// "sem estado guardado": a janela abre no tamanho padrão.
pub fn ler(pasta: &Path) -> Option<EstadoJanela> {
    let bytes = std::fs::read(pasta.join(ARQUIVO)).ok()?;
    let estado: EstadoJanela = serde_json::from_slice(&bytes).ok()?;
    (estado.largura > 0 && estado.altura > 0).then_some(estado)
}

/// Grava `janela.json` por arquivo temporário e `rename`, para uma queda no meio não deixar o
/// arquivo pela metade.
pub fn gravar(pasta: &Path, estado: &EstadoJanela) -> io::Result<()> {
    let temporario = pasta.join(format!("{ARQUIVO}.tmp"));
    let json = serde_json::to_vec_pretty(estado).map_err(io::Error::other)?;
    std::fs::write(&temporario, json)?;
    std::fs::rename(&temporario, pasta.join(ARQUIVO))
}

/// Formato do arquivo do plugin, só com o que é usado.
#[derive(Deserialize)]
struct EstadoDoPlugin {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    #[serde(default)]
    prev_x: Option<i32>,
    #[serde(default)]
    prev_y: Option<i32>,
    #[serde(default)]
    maximized: bool,
}

/// Converte a janela principal do arquivo do plugin. Maximizada, a posição de antes de maximizar
/// fica em `prev_x`/`prev_y` (como o plugin restaurava).
fn ler_do_plugin(arquivo: &Path) -> Option<EstadoJanela> {
    let bytes = std::fs::read(arquivo).ok()?;
    let mut janelas: std::collections::HashMap<String, EstadoDoPlugin> = serde_json::from_slice(&bytes).ok()?;
    let p = janelas.remove(JANELA_PRINCIPAL)?;
    if p.width == 0 || p.height == 0 {
        return None;
    }
    let (x, y) = if p.maximized {
        (p.prev_x.unwrap_or(p.x), p.prev_y.unwrap_or(p.y))
    } else {
        (p.x, p.y)
    };
    Some(EstadoJanela {
        largura: p.width,
        altura: p.height,
        x,
        y,
        maximizada: p.maximized,
    })
}

/// Traz o estado guardado pelo plugin (`pasta_config/.window-state.json`) para `janela.json` em
/// `pasta_dados`, apaga o arquivo do plugin e remove `pasta_config` se ficou vazia. Se
/// `janela.json` já existe, ele prevalece e o arquivo do plugin só é apagado. Sem arquivo do
/// plugin, não faz nada.
///
/// Não roda no build de desenvolvimento: lá `app_config_dir()` é a pasta do app instalado, que o
/// build de desenvolvimento não toca (`pasta_dados`).
pub fn migrar_do_plugin(pasta_config: &Path, pasta_dados: &Path) -> io::Result<()> {
    let antigo = pasta_config.join(ARQUIVO_DO_PLUGIN);
    if !antigo.is_file() {
        return Ok(());
    }
    if ler(pasta_dados).is_none()
        && let Some(estado) = ler_do_plugin(&antigo)
    {
        gravar(pasta_dados, &estado)?;
    }
    std::fs::remove_file(&antigo)?;
    // Só sai se ficou vazia: no Windows `app_config_dir()` é a própria pasta de dados.
    if pasta_config != pasta_dados {
        let _ = std::fs::remove_dir(pasta_config);
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn pasta_temporaria() -> PathBuf {
        static CONTADOR: AtomicU32 = AtomicU32::new(0);
        let pasta = std::env::temp_dir().join(format!(
            "emissor-nfe-janela-{}-{}",
            std::process::id(),
            CONTADOR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&pasta).unwrap();
        pasta
    }

    const PLUGIN: &str = r#"{"main":{"width":1600,"height":1000,"x":120,"y":45,"prev_x":120,"prev_y":45,"maximized":false,"visible":true,"decorated":true,"fullscreen":false}}"#;

    fn estado() -> EstadoJanela {
        EstadoJanela {
            largura: 1600,
            altura: 1000,
            x: 120,
            y: 45,
            maximizada: false,
        }
    }

    #[test]
    fn grava_e_le_de_volta() {
        let pasta = pasta_temporaria();
        gravar(&pasta, &estado()).unwrap();
        assert_eq!(ler(&pasta), Some(estado()));
        assert!(!pasta.join("janela.json.tmp").exists());
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn arquivo_ausente_ou_invalido_vale_como_sem_estado() {
        let pasta = pasta_temporaria();
        assert_eq!(ler(&pasta), None);
        std::fs::write(pasta.join(ARQUIVO), b"{nao e json").unwrap();
        assert_eq!(ler(&pasta), None);
        std::fs::write(
            pasta.join(ARQUIVO),
            br#"{"largura":0,"altura":800,"x":0,"y":0,"maximizada":false}"#,
        )
        .unwrap();
        assert_eq!(ler(&pasta), None);
        std::fs::remove_dir_all(pasta).unwrap();
    }

    /// O bug: no macOS a pasta `br.emissor-nfe.app` continuava existindo (e aparecendo como
    /// aplicativo no Finder) só por causa do arquivo do plugin.
    #[test]
    fn migra_o_arquivo_do_plugin_e_remove_a_pasta_app_vazia() {
        let base = pasta_temporaria();
        let antiga = base.join("br.emissor-nfe.app");
        let dados = base.join("br.emissor-nfe");
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&dados).unwrap();
        std::fs::write(antiga.join(ARQUIVO_DO_PLUGIN), PLUGIN).unwrap();

        migrar_do_plugin(&antiga, &dados).unwrap();

        assert!(!antiga.exists(), "a pasta .app deveria ter saído");
        assert_eq!(ler(&dados), Some(estado()));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn maximizada_guarda_a_posicao_de_antes_de_maximizar() {
        let base = pasta_temporaria();
        let antiga = base.join("config");
        let dados = base.join("dados");
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&dados).unwrap();
        std::fs::write(
            antiga.join(ARQUIVO_DO_PLUGIN),
            r#"{"main":{"width":1400,"height":900,"x":0,"y":25,"prev_x":200,"prev_y":80,"maximized":true}}"#,
        )
        .unwrap();

        migrar_do_plugin(&antiga, &dados).unwrap();

        let lido = ler(&dados).unwrap();
        assert_eq!((lido.x, lido.y, lido.maximizada), (200, 80, true));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn estado_ja_gravado_prevalece_sobre_o_do_plugin() {
        let base = pasta_temporaria();
        let antiga = base.join("config");
        let dados = base.join("dados");
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&dados).unwrap();
        let atual = EstadoJanela {
            largura: 1000,
            ..estado()
        };
        gravar(&dados, &atual).unwrap();
        std::fs::write(antiga.join(ARQUIVO_DO_PLUGIN), PLUGIN).unwrap();

        migrar_do_plugin(&antiga, &dados).unwrap();

        assert_eq!(ler(&dados), Some(atual));
        assert!(!antiga.join(ARQUIVO_DO_PLUGIN).exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn nao_apaga_a_pasta_antiga_com_outros_arquivos() {
        let base = pasta_temporaria();
        let antiga = base.join("config");
        let dados = base.join("dados");
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&dados).unwrap();
        std::fs::write(antiga.join(ARQUIVO_DO_PLUGIN), PLUGIN).unwrap();
        std::fs::write(antiga.join("emissor-nfe.db"), b"conflito").unwrap();

        migrar_do_plugin(&antiga, &dados).unwrap();

        assert_eq!(std::fs::read(antiga.join("emissor-nfe.db")).unwrap(), b"conflito");
        assert!(!antiga.join(ARQUIVO_DO_PLUGIN).exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    /// No Windows `app_config_dir()` e a pasta de dados são a mesma: só o arquivo do plugin sai.
    #[test]
    fn mesma_pasta_de_config_e_de_dados() {
        let pasta = pasta_temporaria();
        std::fs::write(pasta.join(ARQUIVO_DO_PLUGIN), PLUGIN).unwrap();
        std::fs::write(pasta.join("emissor-nfe.db"), b"banco").unwrap();

        migrar_do_plugin(&pasta, &pasta).unwrap();

        assert_eq!(ler(&pasta), Some(estado()));
        assert!(!pasta.join(ARQUIVO_DO_PLUGIN).exists());
        assert!(pasta.join("emissor-nfe.db").exists());
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn sem_arquivo_do_plugin_nao_faz_nada() {
        let base = pasta_temporaria();
        let antiga = base.join("config");
        let dados = base.join("dados");
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&dados).unwrap();

        migrar_do_plugin(&antiga, &dados).unwrap();

        assert!(antiga.exists());
        assert_eq!(ler(&dados), None);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn posicao_fora_de_todos_os_monitores_e_ignorada() {
        let monitor = Area {
            x: 0,
            y: 0,
            largura: 1920,
            altura: 1080,
        };
        assert!(estado().visivel_em(&[monitor]));
        let longe = EstadoJanela {
            x: 5000,
            y: 3000,
            ..estado()
        };
        assert!(!longe.visivel_em(&[monitor]));
        // Monitor à esquerda, com coordenadas negativas.
        let esquerda = Area {
            x: -2560,
            y: 0,
            largura: 2560,
            altura: 1440,
        };
        let la = EstadoJanela { x: -2000, ..estado() };
        assert!(la.visivel_em(&[monitor, esquerda]));
        assert!(!la.visivel_em(&[monitor]));
    }
}
