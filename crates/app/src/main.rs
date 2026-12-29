//! App desktop do Emissor de NF-e (Tauri 2). A interface fica em `ui/` (HTML/CSS/JS sem etapa de
//! build) e chama os comandos de `comandos.rs`, que só repassam para os serviços da biblioteca.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod comandos;

use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use emissor_nfe::{Estado, instancia, pasta_dados, registro};

/// Na primeira abertura (sem tamanho guardado pelo plugin window-state) a janela ocupa 90% da
/// área útil do monitor, centralizada; depois volta sempre com o tamanho e a posição da última vez.
fn dimensionar_primeira_abertura(app: &tauri::App) -> tauri::Result<()> {
    let guardado = app
        .path()
        .app_config_dir()?
        .join(tauri_plugin_window_state::DEFAULT_FILENAME);
    if guardado.exists() {
        return Ok(());
    }
    let Some(janela) = app.get_webview_window("main") else {
        return Ok(());
    };
    if let Some(monitor) = janela.current_monitor()? {
        let area = monitor.work_area().size;
        janela.set_size(tauri::PhysicalSize::new(area.width * 9 / 10, area.height * 9 / 10))?;
        janela.center()?;
    }
    Ok(())
}

/// No build de desenvolvimento o título da janela termina em "— DESENVOLVIMENTO", para não ser
/// confundida com a do app instalado (que usa outra pasta de dados; ver `pasta_dados`).
fn marcar_desenvolvimento(app: &tauri::App) -> tauri::Result<()> {
    if !pasta_dados::DESENVOLVIMENTO {
        return Ok(());
    }
    if let Some(janela) = app.get_webview_window("main") {
        let titulo = janela.title()?;
        janela.set_title(&format!("{titulo} — DESENVOLVIMENTO"))?;
    }
    Ok(())
}

/// No KDE com Wayland, o GTK3 desenha a própria barra de título e destoa do Breeze. Pelo XWayland,
/// quem desenha a barra é o KWin. Só vale quando há XWayland (`DISPLAY`) e ninguém escolheu um
/// `GDK_BACKEND`.
#[cfg(target_os = "linux")]
fn preferir_x11_no_kde() {
    use std::env::var_os;
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p == "KDE"));
    if kde && var_os("WAYLAND_DISPLAY").is_some() && var_os("DISPLAY").is_some() && var_os("GDK_BACKEND").is_none() {
        // SAFETY: chamado no início do `main`, antes de qualquer outra thread existir.
        unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    }
}

fn main() {
    use tauri_plugin_window_state::StateFlags;

    #[cfg(target_os = "linux")]
    preferir_x11_no_kde();

    tauri::Builder::default()
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dados = pasta_dados::resolver(app.path().app_data_dir()?)?;
            std::fs::create_dir_all(&dados)?;
            // Antes de tocar no banco ou no log: outra instância aberta segura a trava. A espera
            // cobre o reinício depois da atualização, em que a instância antiga ainda está saindo.
            let Some(trava) = instancia::adquirir_esperando(&dados, std::time::Duration::from_secs(3))? else {
                if let Some(janela) = app.get_webview_window("main") {
                    let _ = janela.hide();
                }
                app.dialog()
                    .message("O FCN Emissor NF-e já está aberto neste computador.")
                    .title("FCN Emissor NF-e")
                    .kind(MessageDialogKind::Info)
                    .show(|_| std::process::exit(0));
                return Ok(());
            };
            app.manage(trava);
            dimensionar_primeira_abertura(app)?;
            marcar_desenvolvimento(app)?;
            registro::iniciar(&dados);
            app.manage(Estado::novo(dados));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            comandos::versao_app,
            comandos::procurar_atualizacao,
            comandos::instalar_atualizacao,
            comandos::situacao_cofre,
            comandos::criar_cofre,
            comandos::abrir_cofre,
            comandos::bloquear_cofre,
            comandos::listar_empresas,
            comandos::detalhe_empresa,
            comandos::salvar_empresa,
            comandos::desativar_empresa,
            comandos::reativar_empresa,
            comandos::consultar_cnpj,
            comandos::consultar_cep,
            comandos::buscar_municipios,
            comandos::buscar_ncm,
            comandos::buscar_cep_por_endereco,
            comandos::escolher_certificado,
            comandos::importar_certificado,
            comandos::ativar_certificado,
            comandos::status_sefaz,
            comandos::preparar_ativacao_producao,
            comandos::ativar_producao,
            comandos::voltar_homologacao,
            comandos::opcoes_emissao,
            comandos::disponibilidade_emissao,
            comandos::preparar_emissao,
            comandos::confirmar_emissao,
            comandos::listar_notas,
            comandos::meses_notas,
            comandos::detalhe_nota,
            comandos::reenviar_nota,
            comandos::consultar_nota,
            comandos::preparar_cancelamento,
            comandos::cancelar_nota,
            comandos::consultar_cancelamento,
            comandos::preparar_carta_correcao,
            comandos::enviar_carta_correcao,
            comandos::consultar_carta_correcao,
            comandos::exportar_nota,
            comandos::gravar_notas_que_faltam,
            comandos::obter_pasta_notas,
            comandos::escolher_pasta_notas,
            comandos::voltar_pasta_notas_padrao,
            comandos::abrir_pasta_notas,
            comandos::abrir_pasta_emitente,
            comandos::abrir_pasta_nota,
            comandos::responsavel_tecnico,
            comandos::salvar_responsavel_tecnico,
            comandos::numeracao,
            comandos::alterar_numeracao,
            comandos::listar_destinatarios,
            comandos::buscar_destinatarios,
            comandos::destinatario_por_id,
            comandos::salvar_destinatario,
            comandos::desativar_destinatario,
            comandos::reativar_destinatario,
            comandos::listar_produtos,
            comandos::buscar_produtos,
            comandos::produtos_por_id,
            comandos::salvar_produto,
            comandos::escolher_csv_produtos,
            comandos::conferir_importacao,
            comandos::importar_produtos,
            comandos::exportar_empresas,
            comandos::escolher_arquivo_empresas,
            comandos::abrir_arquivo_empresas,
            comandos::importar_empresas,
            comandos::cancelar_importacao_empresas,
            comandos::conferir_numeracao,
            comandos::desativar_produto,
            comandos::reativar_produto,
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o aplicativo");
}
