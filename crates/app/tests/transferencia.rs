//! Exportar e importar empresas pelo serviço do app (spec 0021): exportação com o seletor
//! simulado, abertura do arquivo, prévia, importação e o bloqueio da emissão até conferir a
//! numeração.

mod comum;

use std::path::PathBuf;

use comum::*;
use emissor_nfe::Estado;
use emissor_nfe::emissao::montagem::FormularioEmissao;
use emissor_nfe::servicos::{cadastros, certificados, cofre, notas, status, transferencia};
use nfe_db::empresas::Ambiente;
use nfe_db::numeracao::Numeracao;
use nfe_xml::retornos::exemplos::ret_status;

const SERIE_1_42: Numeracao = Numeracao {
    serie: 1,
    proximo_numero: 42,
};
const SERIE_1_50: Numeracao = Numeracao {
    serie: 1,
    proximo_numero: 50,
};
/// CNPJ do emitente dos testes, como o operador digita.
const CNPJ: &str = "11.222.333/0001-81";

/// Senha da exportação dos testes (diferente da senha mestra [`SENHA`]).
const SENHA_EXPORTACAO: &str = "notas de outra máquina";

/// Exporta o emitente do cenário para `arquivo` e devolve o caminho.
async fn exportar(c: &Cenario, nome: &str) -> PathBuf {
    let arquivo = c.estado.dados.join(nome);
    let destino = arquivo.clone();
    let gravou = transferencia::exportar(
        &c.estado,
        &[c.empresa],
        SENHA_EXPORTACAO.into(),
        SENHA_EXPORTACAO.into(),
        move |_| Some(destino),
    )
    .await
    .unwrap();
    assert!(gravou);
    arquivo
}

/// Abre `arquivo` no estado e devolve a prévia.
async fn abrir(
    estado: &Estado,
    arquivo: PathBuf,
    senha: &str,
) -> Result<Vec<nfe_db::transferencia::ItemPrevia>, String> {
    let escolhido = certificados::registrar_arquivo(estado, arquivo);
    transferencia::abrir(estado, escolhido.id, senha.into()).await
}

/// O banco por fora: empresas, produtos, destinatários e o número de registros da auditoria.
async fn retrato(estado: &Estado) -> (usize, usize, usize, usize) {
    let banco = estado.sessao().unwrap().banco;
    let empresas = banco.empresas(true).await.unwrap();
    let mut produtos = 0;
    let mut destinatarios = 0;
    for e in &empresas {
        produtos += banco.produtos(e.id, true).await.unwrap().len();
        destinatarios += banco.destinatarios(e.id, true).await.unwrap().len();
    }
    let auditoria = banco.auditoria(10_000).await.unwrap().len();
    (empresas.len(), produtos, destinatarios, auditoria)
}

/// CA2: sem empresa marcada ou com a confirmação diferente, o seletor nunca abre e nada é gravado;
/// o erro começa pelo campo. CA4 pelo serviço: a senha fraca também é recusada antes do seletor.
#[tokio::test]
async fn ca2_sem_empresa_ou_confirmacao_diferente_nao_chama_o_destino() {
    let c = cenario("transf-ca2").await;
    let casos: [(&[i64], &str, &str, &str); 3] = [
        (&[], SENHA_EXPORTACAO, SENHA_EXPORTACAO, "empresas: "),
        (
            &[c.empresa],
            SENHA_EXPORTACAO,
            "notas de outra maquina",
            "confirmação da senha: ",
        ),
        (&[c.empresa], "1234567890", "1234567890", "senha da exportação: "),
    ];
    for (ids, senha, confirmacao, campo) in casos {
        let erro = transferencia::exportar(&c.estado, ids, senha.into(), confirmacao.into(), |_| {
            panic!("o seletor não podia abrir")
        })
        .await
        .unwrap_err();
        assert!(erro.starts_with(campo), "{erro}");
    }
    // Seletor cancelado: nada gravado, sem erro.
    let antes = retrato(&c.estado).await;
    let gravou = transferencia::exportar(
        &c.estado,
        &[c.empresa],
        SENHA_EXPORTACAO.into(),
        SENHA_EXPORTACAO.into(),
        |nome| {
            assert!(nome.starts_with("empresas-") && nome.ends_with(".nfeemp"), "{nome}");
            None
        },
    )
    .await
    .unwrap();
    assert!(!gravou);
    assert_eq!(retrato(&c.estado).await, antes);
    let sobras: Vec<_> = std::fs::read_dir(&c.estado.dados)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("nfeemp"))
        .collect();
    assert!(sobras.is_empty());
    // Cofre bloqueado: recusa.
    cofre::bloquear(&c.estado).await.unwrap();
    let erro = transferencia::exportar(
        &c.estado,
        &[c.empresa],
        SENHA_EXPORTACAO.into(),
        SENHA_EXPORTACAO.into(),
        |_| panic!("o seletor não podia abrir"),
    )
    .await
    .unwrap_err();
    assert_eq!(erro, emissor_nfe::estado::COFRE_BLOQUEADO);
}

/// A senha mestra não serve de senha da exportação: quem recebe o arquivo e a senha poderia abrir o
/// cofre desta máquina. Recusa antes do seletor, junto do campo da senha, e nada é gravado.
#[tokio::test]
async fn senha_mestra_recusada_na_exportacao() {
    let c = cenario("transf-mestra").await;
    let antes = retrato(&c.estado).await;
    let erro = transferencia::exportar(&c.estado, &[c.empresa], SENHA.into(), SENHA.into(), |_| {
        panic!("o seletor não podia abrir")
    })
    .await
    .unwrap_err();
    assert_eq!(
        erro,
        "senha da exportação: não pode ser a senha mestra; use outra frase"
    );
    assert_eq!(retrato(&c.estado).await, antes);
}

/// CA3: o arquivo gravado não abre com a senha mestra, só com a da exportação.
#[tokio::test]
async fn ca3_arquivo_gravado_nao_abre_com_a_senha_mestra() {
    let origem = cenario("transf-ca3-origem").await;
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    let bytes = std::fs::read(&arquivo).unwrap();
    assert!(bytes.starts_with(b"FCN-NFEEMP"));
    assert!(!bytes.windows(14).any(|w| w == b"11222333000181"));

    let destino = estado_aberto("transf-ca3-destino").await;
    let erro = abrir(&destino, arquivo.clone(), SENHA).await.unwrap_err();
    assert_eq!(erro, "senha da exportação: incorreta");
    let previa = abrir(&destino, arquivo, SENHA_EXPORTACAO).await.unwrap();
    assert_eq!(previa.len(), 1);
}

/// CA5: senha errada, byte trocado, outro formato e versão nova recusam cada um com a sua
/// mensagem, e o banco não muda.
#[tokio::test]
async fn ca5_cada_erro_e_o_banco_nao_muda() {
    let origem = cenario("transf-ca5-origem").await;
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    let bom = std::fs::read(&arquivo).unwrap();
    let destino = estado_aberto("transf-ca5-destino").await;
    let antes = retrato(&destino).await;

    let variante = |nome: &str, mudar: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = bom.clone();
        mudar(&mut bytes);
        let caminho = origem.estado.dados.join(nome);
        std::fs::write(&caminho, bytes).unwrap();
        caminho
    };
    let casos = [
        (
            arquivo.clone(),
            "outra senha qualquer",
            "senha da exportação: incorreta",
        ),
        (
            variante("trocado.nfeemp", &|b| {
                let n = b.len();
                b[n / 2] ^= 1;
            }),
            SENHA_EXPORTACAO,
            "o arquivo está corrompido ou incompleto",
        ),
        (
            variante("outro.nfeemp", &|b| b[..10].copy_from_slice(b"FCN-NFSEMP")),
            SENHA_EXPORTACAO,
            "o arquivo não é uma exportação de empresas do FCN Emissor NF-e",
        ),
        (
            variante("versao.nfeemp", &|b| b[10..12].copy_from_slice(&9u16.to_be_bytes())),
            SENHA_EXPORTACAO,
            "o arquivo é de uma versão mais nova do app (formato 9); atualize o app para abri-lo",
        ),
        (
            variante("vazio.nfeemp", &|b| b.clear()),
            SENHA_EXPORTACAO,
            "o arquivo está vazio",
        ),
    ];
    for (caminho, senha, mensagem) in casos {
        assert_eq!(abrir(&destino, caminho, senha).await.unwrap_err(), mensagem);
    }
    assert_eq!(retrato(&destino).await, antes);
    // Nenhum arquivo aberto: "Importar" não tem o que gravar.
    assert!(
        transferencia::importar(&destino, &["11222333000181".into()])
            .await
            .is_err()
    );
    assert_eq!(retrato(&destino).await, antes);
}

/// CA6 pelo serviço: "já existe" e "nova", com as contagens.
#[tokio::test]
async fn ca6_previa_pelo_servico() {
    let origem = cenario("transf-ca6-origem").await;
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    // O destino já tem o mesmo CNPJ.
    let destino = cenario("transf-ca6-destino").await;
    let previa = abrir(&destino.estado, arquivo.clone(), SENHA_EXPORTACAO).await.unwrap();
    assert_eq!(previa.len(), 1);
    assert!(previa[0].ja_existe);
    assert_eq!((previa[0].produtos, previa[0].destinatarios), (1, 1));
    let novo = estado_aberto("transf-ca6-vazio").await;
    let previa = abrir(&novo, arquivo, SENHA_EXPORTACAO).await.unwrap();
    assert!(!previa[0].ja_existe);
}

/// Importa o arquivo do cenário num destino vazio, com certificado e responsável técnico, e
/// devolve o destino e o id da empresa importada.
async fn importada(nome: &str) -> (Estado, i64, i64, i64) {
    importada_com(nome, Ambiente::Homologacao, true, true).await
}

/// Como [`importada`], com o ambiente da origem e com ou sem certificado e responsável técnico.
async fn importada_com(
    nome: &str,
    ambiente: Ambiente,
    com_certificado: bool,
    com_responsavel: bool,
) -> (Estado, i64, i64, i64) {
    let origem = cenario(&format!("{nome}-origem")).await;
    let banco_origem = origem.estado.sessao().unwrap().banco;
    banco_origem
        .alterar_numeracao(origem.empresa, Ambiente::Homologacao, SERIE_1_42)
        .await
        .unwrap();
    if ambiente == Ambiente::Producao {
        banco_origem
            .ativar_producao(origem.empresa, SERIE_1_42, 107)
            .await
            .unwrap();
    }
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    let destino = estado_aberto(&format!("{nome}-destino")).await;
    let previa = abrir(&destino, arquivo, SENHA_EXPORTACAO).await.unwrap();
    let cnpjs: Vec<String> = previa.iter().map(|i| i.cnpj.clone()).collect();
    let importadas = transferencia::importar(&destino, &cnpjs).await.unwrap();
    assert!(importadas[0].criada);
    let banco = destino.sessao().unwrap().banco;
    let id = banco.empresas(false).await.unwrap()[0].id;
    if com_certificado {
        let arquivo = certificados::registrar_arquivo(&destino, pfx_de_teste());
        certificados::importar(&destino, id, arquivo.id, SENHA_PFX.into())
            .await
            .unwrap();
    }
    if com_responsavel {
        cadastros::salvar_responsavel_tecnico(&destino, formulario_responsavel())
            .await
            .unwrap();
    }
    let destinatario = banco.destinatarios(id, false).await.unwrap()[0].id;
    let produto = banco.produtos(id, false).await.unwrap()[0].id;
    (destino, id, destinatario, produto)
}

fn formulario_emissao(destinatario: i64, produto: i64) -> FormularioEmissao {
    FormularioEmissao {
        destinatario_id: destinatario,
        itens: vec![linha(produto, "2", "50,00")],
        natureza_operacao: "Venda de mercadoria".into(),
        forma_pagamento: "17".into(),
        consumidor_final: true,
        informacoes_complementares: String::new(),
    }
}

/// CA7: a empresa importada não passa da revisão, com a mensagem de conferir a numeração; o Status
/// da SEFAZ continua funcionando.
#[tokio::test]
async fn ca7_revisar_recusado_e_status_liberado() {
    let (destino, id, destinatario, produto) = importada("transf-ca7").await;
    let erro = notas::preparar(&destino, id, formulario_emissao(destinatario, produto))
        .await
        .unwrap_err();
    assert_eq!(erro, nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO);
    let disponibilidade = notas::disponibilidade(&destino, id).await.unwrap();
    assert!(!disponibilidade.disponivel);
    assert_eq!(
        disponibilidade.motivos,
        [nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO]
    );

    let sefaz = SefazSimulada::com(vec![Ok(ret_status("107", "Servico em Operacao"))]);
    let r = status::consultar(&destino, id, |_, _| Ok(&sefaz)).await.unwrap();
    assert_eq!(r.c_stat, 107);
}

/// Caso de borda: a empresa que já existe e está ocupada (uma emissão em andamento) recusa a
/// importação inteira, sem gravar nada.
#[tokio::test]
async fn empresa_ocupada_recusa_a_importacao() {
    let origem = cenario("transf-ocupada-origem").await;
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    let destino = cenario("transf-ocupada-destino").await;
    let previa = abrir(&destino.estado, arquivo, SENHA_EXPORTACAO).await.unwrap();
    let antes = retrato(&destino.estado).await;

    // Uma consulta de status presa na SEFAZ ocupa o emitente.
    let (libera, portao) = tokio::sync::oneshot::channel();
    let sefaz = SefazSimulada::com(vec![Ok(ret_status("107", "Servico em Operacao"))]);
    *sefaz.portao.borrow_mut() = Some(portao);
    let consulta = status::consultar(&destino.estado, destino.empresa, |_, _| Ok(&sefaz));
    let importacao = async {
        tokio::task::yield_now().await;
        let r = transferencia::importar(&destino.estado, &[previa[0].cnpj.clone()]).await;
        let _ = libera.send(());
        r
    };
    let (consulta, importacao) = tokio::join!(consulta, importacao);
    consulta.unwrap();
    let erro = importacao.unwrap_err();
    assert!(erro.contains("em andamento"), "{erro}");
    let depois = retrato(&destino.estado).await;
    assert_eq!((depois.0, depois.1, depois.2), (antes.0, antes.1, antes.2));
    // Livre, a mesma prévia importa.
    let importadas = transferencia::importar(&destino.estado, &[previa[0].cnpj.clone()])
        .await
        .unwrap();
    assert!(!importadas[0].criada);
}

/// O bloqueio do cofre descarta o arquivo aberto: depois de abrir o cofre de novo, "Importar" pede
/// para abrir o arquivo outra vez.
#[tokio::test]
async fn bloquear_limpa_o_pacote_aberto() {
    let origem = cenario("transf-bloquear-origem").await;
    let arquivo = exportar(&origem, "empresas.nfeemp").await;
    let destino = estado_aberto("transf-bloquear-destino").await;
    let previa = abrir(&destino, arquivo, SENHA_EXPORTACAO).await.unwrap();
    cofre::bloquear(&destino).await.unwrap();
    cofre::abrir(&destino, SENHA.into()).await.unwrap();
    let erro = transferencia::importar(&destino, &[previa[0].cnpj.clone()])
        .await
        .unwrap_err();
    assert!(erro.contains("abra o arquivo"), "{erro}");
    assert!(destino.sessao().unwrap().banco.empresas(true).await.unwrap().is_empty());
}

/// O cliente da SEFAZ que nunca devia ser montado (Homologação não consulta).
fn sem_sefaz(_: &nfe_cert::CertificadoA1, _: Ambiente) -> Result<&'static SefazSimulada, String> {
    panic!("a conferência em Homologação não consulta a SEFAZ")
}

/// A última ação da auditoria e o detalhe.
async fn ultima_auditoria(estado: &Estado) -> (String, Option<String>) {
    let (_, acao, _, detalhe) = estado.sessao().unwrap().banco.auditoria(1).await.unwrap().remove(0);
    (acao, detalhe)
}

async fn marcada(estado: &Estado, id: i64) -> bool {
    estado
        .sessao()
        .unwrap()
        .banco
        .empresa(id)
        .await
        .unwrap()
        .conferir_numeracao
}

/// CA8: conferir 1/50 em Homologação tira a marca, e a revisão passa com o número 50.
#[tokio::test]
async fn ca8_conferir_libera_a_emissao() {
    let (destino, id, destinatario, produto) = importada("transf-ca8").await;
    let empresa = transferencia::conferir_numeracao(&destino, id, SERIE_1_50, "", sem_sefaz)
        .await
        .unwrap();
    assert!(!empresa.conferir_numeracao);
    let revisao = notas::preparar(&destino, id, formulario_emissao(destinatario, produto))
        .await
        .unwrap();
    assert_eq!((revisao.serie, revisao.numero), (1, 50));
    assert_eq!(
        ultima_auditoria(&destino).await,
        (
            "numeracao_conferida".into(),
            Some("ambiente homologacao; série 1; próximo número 50".into())
        )
    );
    // Já conferida: não há o que conferir de novo.
    assert!(
        transferencia::conferir_numeracao(&destino, id, SERIE_1_50, "", sem_sefaz)
            .await
            .is_err()
    );
}

/// CA9: a numeração mudada pelo cadastro não libera a emissão.
#[tokio::test]
async fn ca9_numeracao_pelo_cadastro_nao_libera() {
    let (destino, id, destinatario, produto) = importada("transf-ca9").await;
    cadastros::alterar_numeracao(&destino, id, SERIE_1_50).await.unwrap();
    assert!(marcada(&destino, id).await);
    let erro = notas::preparar(&destino, id, formulario_emissao(destinatario, produto))
        .await
        .unwrap_err();
    assert_eq!(erro, nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO);
}

/// Confere em Produção uma empresa importada assim e devolve o erro; a marca fica e a recusa vai
/// para a auditoria com o motivo, nunca com o CNPJ digitado.
async fn recusa_em_producao(
    nome: &str,
    com_certificado: bool,
    com_responsavel: bool,
    cnpj: &str,
    sefaz: &SefazSimulada,
) -> (String, String) {
    let (destino, id, _, _) = importada_com(nome, Ambiente::Producao, com_certificado, com_responsavel).await;
    assert_eq!(
        destino.sessao().unwrap().banco.empresa(id).await.unwrap().ambiente,
        Ambiente::Producao
    );
    let erro = transferencia::conferir_numeracao(&destino, id, SERIE_1_50, cnpj, sefaz.cliente())
        .await
        .unwrap_err();
    assert!(marcada(&destino, id).await, "{erro}");
    let (acao, detalhe) = ultima_auditoria(&destino).await;
    assert_eq!(acao, "conferencia_recusada");
    let detalhe = detalhe.unwrap();
    for errado in ["98.765.432/0001-98", "98765432000198"] {
        assert!(!detalhe.contains(errado), "CNPJ digitado na auditoria");
    }
    (erro, detalhe)
}

/// CA10: sem certificado ativo, a marca fica.
#[tokio::test]
async fn ca10_producao_sem_certificado() {
    let sefaz = SefazSimulada::default();
    let (erro, motivo) = recusa_em_producao("transf-ca10-cert", false, true, CNPJ, &sefaz).await;
    assert!(erro.contains("sem certificado ativo"), "{erro}");
    assert!(motivo.contains("sem certificado ativo"), "{motivo}");
    assert!(sefaz.pedidos.borrow().is_empty());
}

/// CA10: o CNPJ digitado errado recusa antes de falar com a SEFAZ.
#[tokio::test]
async fn ca10_cnpj_errado() {
    let sefaz = SefazSimulada::default();
    let (erro, motivo) = recusa_em_producao("transf-ca10-cnpj", true, true, "98.765.432/0001-98", &sefaz).await;
    assert!(erro.contains("CNPJ digitado não confere"), "{erro}");
    assert_eq!(motivo, "CNPJ de confirmação não confere");
    assert!(sefaz.pedidos.borrow().is_empty());
}

/// CA10: sem responsável técnico, a marca fica.
#[tokio::test]
async fn ca10_sem_responsavel() {
    let sefaz = SefazSimulada::default();
    let (erro, motivo) = recusa_em_producao("transf-ca10-resp", true, false, CNPJ, &sefaz).await;
    assert_eq!(
        erro,
        "configure o responsável técnico antes de conferir a numeração em Produção"
    );
    assert_eq!(motivo, "responsável técnico não cadastrado");
}

/// CA10: o status de Produção diferente de 107 mantém a marca, com o motivo.
#[tokio::test]
async fn ca10_status_diferente_de_107() {
    let sefaz = SefazSimulada::com(vec![Ok(ret_status("108", "Servico Paralisado Momentaneamente"))]);
    let (erro, motivo) = recusa_em_producao("transf-ca10-108", true, true, CNPJ, &sefaz).await;
    assert!(
        erro.contains("cStat 108") && erro.ends_with("a numeração não foi conferida"),
        "{erro}"
    );
    assert!(motivo.starts_with("status da SEFAZ de Produção: cStat 108"), "{motivo}");
    assert_eq!(*sefaz.ambientes.borrow(), [Ambiente::Producao]);
}

/// R8: com tudo em ordem e o 107 da SEFAZ de Produção, a marca sai.
#[tokio::test]
async fn ca10_producao_com_107_libera() {
    let (destino, id, _, _) = importada_com("transf-ca10-107", Ambiente::Producao, true, true).await;
    let sefaz = SefazSimulada::com(vec![Ok(ret_status("107", "Servico em Operacao"))]);
    let empresa = transferencia::conferir_numeracao(&destino, id, SERIE_1_50, "11222333000181", sefaz.cliente())
        .await
        .unwrap();
    assert!(!empresa.conferir_numeracao);
    assert_eq!(empresa.ambiente, Ambiente::Producao);
    assert_eq!(
        destino
            .sessao()
            .unwrap()
            .banco
            .numeracao(id, Ambiente::Producao)
            .await
            .unwrap(),
        SERIE_1_50
    );
    assert_eq!(
        ultima_auditoria(&destino).await.1.as_deref(),
        Some("ambiente producao; série 1; próximo número 50; status cStat 107")
    );
}
