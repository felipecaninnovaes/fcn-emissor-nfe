//! Pasta de dados do aplicativo. No macOS o nome padrão do Tauri (`br.emissor-nfe.app`) termina
//! em `.app`, e o Finder passa a tratar a pasta como pacote de aplicativo. Lá usamos o nome sem o
//! sufixo e movemos para ele, na primeira execução, o que já existia na pasta antiga
//! (ADR 0014 do Emissor de NFS-e, copiada aqui pela ADR 0007).
//!
//! O build de desenvolvimento (`cargo run`, `just app`) tem o mesmo `identifier` do instalado e
//! usaria a mesma pasta. Ele usa `br.emissor-nfe.dev`, ao lado da do instalado, e nunca passa
//! pela migração do macOS: assim não move nem altera os dados de quem usa o app instalado.

use std::io;
#[cfg(any(target_os = "macos", test))]
use std::path::Path;
use std::path::PathBuf;

/// Build de desenvolvimento (debug): pasta de dados `.dev`, pasta das notas `NF-e-dev` e título
/// da janela com "DESENVOLVIMENTO". Automático, sem variável de ambiente nem configuração. O
/// `cargo test` roda em debug: a lógica que depende disto recebe o valor por parâmetro.
pub const DESENVOLVIMENTO: bool = cfg!(debug_assertions);

/// Nome da pasta de dados do build de desenvolvimento, ao lado da do instalado.
const NOME_DESENVOLVIMENTO: &str = "br.emissor-nfe.dev";

/// Nome da pasta de dados no macOS, sem o sufixo `.app`.
#[cfg(any(target_os = "macos", test))]
const NOME_MACOS: &str = "br.emissor-nfe";

/// Pasta de dados a usar, a partir da que o Tauri sugere (`app_data_dir()`).
pub fn resolver(padrao: PathBuf) -> io::Result<PathBuf> {
    resolver_em(padrao, DESENVOLVIMENTO)
}

/// [`resolver`] com o modo explícito. Em desenvolvimento a troca vem antes da migração do
/// macOS: a pasta do instalado não é movida nem alterada.
fn resolver_em(padrao: PathBuf, desenvolvimento: bool) -> io::Result<PathBuf> {
    if desenvolvimento {
        return Ok(padrao.with_file_name(NOME_DESENVOLVIMENTO));
    }
    #[cfg(target_os = "macos")]
    {
        let nova = padrao.with_file_name(NOME_MACOS);
        migrar(&padrao, &nova)?;
        Ok(nova)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(padrao)
    }
}

/// Move o conteúdo de `antiga` para `nova` sem sobrescrever nada, arquivo a arquivo (cada
/// `rename` é atômico; se for interrompida, a próxima execução completa). O arquivo do antigo
/// plugin `window-state` fica onde está: `janela::migrar_do_plugin` o converte depois e remove a
/// pasta antiga, que então ficou vazia.
#[cfg(any(target_os = "macos", test))]
fn migrar(antiga: &Path, nova: &Path) -> io::Result<()> {
    if !antiga.is_dir() || antiga == nova {
        return Ok(());
    }
    std::fs::create_dir_all(nova)?;
    for entrada in std::fs::read_dir(antiga)? {
        let origem = entrada?.path();
        let Some(nome) = origem.file_name() else {
            continue;
        };
        if nome == crate::janela::ARQUIVO_DO_PLUGIN {
            continue;
        }
        let destino = nova.join(nome);
        if !destino.exists() {
            std::fs::rename(&origem, &destino)?;
        }
    }
    // Só remove a pasta antiga se ficou vazia; o que restou (conflito ou o arquivo do antigo
    // `window-state`, que `janela` trata) fica.
    let _ = std::fs::remove_dir(antiga);
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn pasta_temporaria() -> PathBuf {
        static CONTADOR: AtomicU32 = AtomicU32::new(0);
        let pasta = std::env::temp_dir().join(format!(
            "emissor-nfe-pasta-dados-{}-{}",
            std::process::id(),
            CONTADOR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&pasta).unwrap();
        pasta
    }

    fn par(base: &Path) -> (PathBuf, PathBuf) {
        (base.join("br.emissor-nfe.app"), base.join(NOME_MACOS))
    }

    #[test]
    fn desenvolvimento_usa_pasta_propria_sem_tocar_na_do_instalado() {
        let base = pasta_temporaria();
        let instalado = base.join("br.emissor-nfe.app");
        std::fs::create_dir_all(&instalado).unwrap();
        std::fs::write(instalado.join("emissor-nfe.db"), b"banco de producao").unwrap();

        let dados = resolver_em(instalado.clone(), true).unwrap();

        assert_eq!(dados, base.join("br.emissor-nfe.dev"));
        let nomes: Vec<_> = std::fs::read_dir(&instalado)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(nomes, ["emissor-nfe.db"]);
        assert_eq!(
            std::fs::read(instalado.join("emissor-nfe.db")).unwrap(),
            b"banco de producao"
        );
        assert!(!base.join(NOME_MACOS).exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn release_usa_a_pasta_do_tauri() {
        let base = pasta_temporaria();
        let instalado = base.join("br.emissor-nfe.app");

        let dados = resolver_em(instalado.clone(), false).unwrap();

        #[cfg(not(target_os = "macos"))]
        assert_eq!(dados, instalado);
        #[cfg(target_os = "macos")]
        assert_eq!(dados, base.join(NOME_MACOS));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn move_a_pasta_inteira_quando_a_nova_nao_existe() {
        let base = pasta_temporaria();
        let (antiga, nova) = par(&base);
        std::fs::create_dir_all(antiga.join("backups")).unwrap();
        std::fs::write(antiga.join("emissor-nfe.db"), b"banco").unwrap();
        std::fs::write(antiga.join("emissor-nfe.cofre"), b"cofre").unwrap();
        std::fs::write(antiga.join("backups/a.nfbk"), b"bkp").unwrap();

        migrar(&antiga, &nova).unwrap();

        assert!(!antiga.exists());
        assert_eq!(std::fs::read(nova.join("emissor-nfe.db")).unwrap(), b"banco");
        assert_eq!(std::fs::read(nova.join("emissor-nfe.cofre")).unwrap(), b"cofre");
        assert_eq!(std::fs::read(nova.join("backups/a.nfbk")).unwrap(), b"bkp");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn nao_sobrescreve_o_que_ja_existe_na_nova() {
        let base = pasta_temporaria();
        let (antiga, nova) = par(&base);
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::create_dir_all(&nova).unwrap();
        std::fs::write(antiga.join("emissor-nfe.db"), b"antigo").unwrap();
        std::fs::write(antiga.join("aparencia.json"), b"{}").unwrap();
        std::fs::write(nova.join("emissor-nfe.db"), b"novo").unwrap();

        migrar(&antiga, &nova).unwrap();

        assert_eq!(std::fs::read(nova.join("emissor-nfe.db")).unwrap(), b"novo");
        assert_eq!(std::fs::read(nova.join("aparencia.json")).unwrap(), b"{}");
        // O arquivo em conflito não é apagado.
        assert_eq!(std::fs::read(antiga.join("emissor-nfe.db")).unwrap(), b"antigo");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn mantem_o_arquivo_do_window_state_na_pasta_antiga() {
        let base = pasta_temporaria();
        let (antiga, nova) = par(&base);
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::write(antiga.join("emissor-nfe.db"), b"banco").unwrap();
        let estado = antiga.join(crate::janela::ARQUIVO_DO_PLUGIN);
        std::fs::write(&estado, b"{}").unwrap();

        migrar(&antiga, &nova).unwrap();

        assert!(estado.exists());
        assert!(!nova.join(crate::janela::ARQUIVO_DO_PLUGIN).exists());
        assert!(nova.join("emissor-nfe.db").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn sem_pasta_antiga_nao_faz_nada() {
        let base = pasta_temporaria();
        let (antiga, nova) = par(&base);

        migrar(&antiga, &nova).unwrap();

        assert!(!antiga.exists() && !nova.exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn migracao_repetida_e_inofensiva() {
        let base = pasta_temporaria();
        let (antiga, nova) = par(&base);
        std::fs::create_dir_all(&antiga).unwrap();
        std::fs::write(antiga.join("emissor-nfe.db"), b"banco").unwrap();

        migrar(&antiga, &nova).unwrap();
        migrar(&antiga, &nova).unwrap();

        assert_eq!(std::fs::read(nova.join("emissor-nfe.db")).unwrap(), b"banco");
        std::fs::remove_dir_all(base).unwrap();
    }
}
