//! Spec 0021, CA15 (R11): a exportação e a importação deixam os registros na auditoria e no log, e
//! a senha da exportação não aparece em nenhum deles. Arquivo próprio porque o log
//! (`registro::iniciar`) é global no processo.

mod comum;

use std::time::Duration;

use comum::*;
use emissor_nfe::servicos::{certificados, cofre, empresas, transferencia};
use emissor_nfe::{Estado, registro};

const SENHA_EXPORTACAO: &str = "segredo da transferência";

#[tokio::test]
async fn ca15_auditoria_e_log_sem_a_senha() {
    let dir = std::env::temp_dir().join(format!("emissor-nfe-app-fluxo-transferencia-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    registro::iniciar(&dir);

    let origem = Estado::novo(dir.join("origem"));
    std::fs::create_dir_all(&origem.dados).unwrap();
    cofre::criar(&origem, SENHA.into()).await.unwrap();
    let empresa = empresas::salvar(&origem, None, formulario_empresa()).await.unwrap().id;
    let arquivo = dir.join("empresas.nfeemp");
    let destino_arquivo = arquivo.clone();
    assert!(
        transferencia::exportar(
            &origem,
            &[empresa],
            SENHA_EXPORTACAO.into(),
            SENHA_EXPORTACAO.into(),
            move |_| Some(destino_arquivo),
        )
        .await
        .unwrap()
    );

    let destino = Estado::novo(dir.join("destino"));
    std::fs::create_dir_all(&destino.dados).unwrap();
    cofre::criar(&destino, SENHA.into()).await.unwrap();
    let escolhido = certificados::registrar_arquivo(&destino, arquivo);
    // Uma senha errada antes da certa.
    assert!(
        transferencia::abrir(&destino, escolhido.id, "senha errada da transferência".into())
            .await
            .is_err()
    );
    let previa = transferencia::abrir(&destino, escolhido.id, SENHA_EXPORTACAO.into())
        .await
        .unwrap();
    transferencia::importar(&destino, &[previa[0].cnpj.clone()])
        .await
        .unwrap();

    let registros = |estado: &Estado| {
        let banco = estado.sessao().unwrap().banco;
        async move {
            banco
                .auditoria(1000)
                .await
                .unwrap()
                .into_iter()
                .map(|(_, acao, _, detalhe)| format!("{acao} {}\n", detalhe.unwrap_or_default()))
                .collect::<String>()
        }
    };
    let auditoria = format!("{}{}", registros(&origem).await, registros(&destino).await);
    assert!(auditoria.contains("empresas_exportadas 11222333000181"), "{auditoria}");
    assert!(
        auditoria.contains("empresa_importada criada; 0 produtos, 0 destinatários"),
        "{auditoria}"
    );

    let mut log = String::new();
    for _ in 0..100 {
        log = registro::ultimas_linhas(&dir, 20_000);
        if log.contains("empresas importadas") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for mensagem in [
        "empresas exportadas",
        "arquivo de empresas aberto",
        "empresas importadas",
    ] {
        assert!(log.contains(mensagem), "sem \"{mensagem}\" no log:\n{log}");
    }
    for (nome, texto) in [("auditoria", &auditoria), ("log", &log)] {
        for segredo in [SENHA_EXPORTACAO, "senha errada da transferência", SENHA] {
            assert!(!texto.contains(segredo), "senha no {nome}");
        }
        // Nem o conteúdo do arquivo: nada do endereço do emitente.
        assert!(!texto.contains("Rua das Flores"), "conteúdo do arquivo no {nome}");
    }
}
