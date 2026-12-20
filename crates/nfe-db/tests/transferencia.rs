//! Exportação e importação de empresas entre máquinas (spec 0021).

mod comum;

use comum::{banco_com_empresas, formulario_destinatario, formulario_produto};
use nfe_core::Crt;
use nfe_db::destinatarios::{FormularioDestinatario, NovoDestinatario};
use nfe_db::empresas::Ambiente;
use nfe_db::numeracao::Numeracao;
use nfe_db::pacote::NumeracaoExportada;
use nfe_db::produtos::{FormularioProduto, NovoProduto};
use nfe_db::{Banco, ErroBanco};

fn produto(codigo: &str, preco: &str) -> NovoProduto {
    NovoProduto::de_formulario(
        FormularioProduto {
            codigo: codigo.into(),
            preco: preco.into(),
            ..formulario_produto()
        },
        Crt::SimplesNacional,
    )
    .unwrap()
}

fn destinatario(documento: &str) -> NovoDestinatario {
    NovoDestinatario::de_formulario(FormularioDestinatario {
        documento: documento.into(),
        ..formulario_destinatario()
    })
    .unwrap()
}

/// O emitente da CA1: 3 produtos (1 inativo), 2 destinatários e numeração de Homologação 1/42.
async fn emitente_da_ca1(banco: &Banco, id: i64) {
    for (codigo, preco) in [("A", "10"), ("B", "20,5"), ("C", "0,0001")] {
        banco.cadastrar_produto(id, &produto(codigo, preco)).await.unwrap();
    }
    let c = banco
        .produtos(id, false)
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.codigo == "C")
        .unwrap();
    banco.desativar_produto(c.id).await.unwrap();
    for documento in ["529.982.247-25", "11.444.777/0001-61"] {
        banco
            .cadastrar_destinatario(id, &destinatario(documento))
            .await
            .unwrap();
    }
    banco
        .alterar_numeracao(
            id,
            Ambiente::Homologacao,
            Numeracao {
                serie: 1,
                proximo_numero: 42,
            },
        )
        .await
        .unwrap();
}

/// CA1: o pacote tem o emitente, os 3 produtos com a situação e a tributação, os 2
/// destinatários e a numeração 1/42; e nada além disso.
#[tokio::test]
async fn ca1_exporta_emitente_produtos_destinatarios_e_numeracao() {
    let (banco, id, _) = banco_com_empresas().await;
    emitente_da_ca1(&banco, id).await;

    let pacote = banco.pacote_de(&[id]).await.unwrap();
    assert_eq!(pacote.empresas.len(), 1);
    let e = &pacote.empresas[0];
    assert_eq!(e.emitente.cnpj, "11222333000181");
    assert_eq!(e.emitente.razao_social, "EMPRESA TESTE LTDA");
    assert_eq!(e.emitente.ie, "110042490114");
    assert_eq!(e.ambiente, Ambiente::Homologacao);
    assert_eq!(
        e.numeracoes,
        [NumeracaoExportada {
            ambiente: Ambiente::Homologacao,
            serie: 1,
            proximo_numero: 42
        }]
    );
    let produtos: Vec<_> = e
        .produtos
        .iter()
        .map(|p| (p.formulario.codigo.as_str(), p.formulario.preco.as_str(), p.ativo))
        .collect();
    assert_eq!(
        produtos,
        [("A", "10", true), ("B", "20,5", true), ("C", "0,0001", false)]
    );
    let a = &e.produtos[0].formulario;
    assert_eq!(a.csosn.as_deref(), Some("102"));
    assert_eq!(a.cfop_interno.as_deref(), Some("5102"));
    assert_eq!(a.c_class_trib.as_deref(), Some("000001"));
    assert_eq!(e.destinatarios.len(), 2);
    assert!(e.destinatarios.iter().all(|d| d.ativo));

    // Nada além do que R2 lista: nenhuma nota, certificado ou responsável técnico.
    let json = serde_json::to_value(&pacote).unwrap();
    let mut chaves: Vec<_> = json["empresas"][0].as_object().unwrap().keys().cloned().collect();
    chaves.sort();
    assert_eq!(
        chaves,
        [
            "aliquotasSnAlteradasEm",
            "ambiente",
            "destinatarios",
            "emitente",
            "numeracoes",
            "pCredSnAlteradoEm",
            "produtos"
        ]
    );
    let texto = json.to_string().to_lowercase();
    for proibido in ["certificado", "pfx", "responsavel", "csrt", "chave", "nota"] {
        assert!(!texto.contains(proibido), "{proibido} no pacote");
    }
}

/// Só empresas ativas são exportadas; sem empresa marcada, nada é exportado.
#[tokio::test]
async fn exporta_so_ativas() {
    let (banco, a, b) = banco_com_empresas().await;
    banco.desativar_empresa(b).await.unwrap();
    let erro = banco.pacote_de(&[a, b]).await.unwrap_err();
    assert!(erro.to_string().contains("desativada"), "{erro}");
    assert!(matches!(
        banco.pacote_de(&[999]).await,
        Err(ErroBanco::NaoEncontrado("empresa"))
    ));
    assert!(matches!(banco.pacote_de(&[]).await, Err(ErroBanco::Regra(_))));
    // O mesmo id duas vezes vai uma vez só.
    assert_eq!(banco.pacote_de(&[a, a]).await.unwrap().empresas.len(), 1);
    // Sem numeração gravada, nenhuma vai no arquivo.
    assert!(banco.pacote_de(&[a]).await.unwrap().empresas[0].numeracoes.is_empty());
}
