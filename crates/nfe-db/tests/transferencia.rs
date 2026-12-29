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

/// Um cadastro que a importação recusaria não sai no arquivo: o produto cadastrado no Simples sem
/// CST do ICMS, depois que o emitente passou ao Regime Normal (CRT 3). A exportação recusa com a
/// empresa e o produto, como a importação diria, e o operador corrige o cadastro aqui.
#[tokio::test]
async fn exportacao_recusa_o_que_a_importacao_recusaria() {
    let (banco, id, _) = banco_com_empresas().await;
    banco.cadastrar_produto(id, &produto("P1", "10")).await.unwrap();
    let crt3 = nfe_db::empresas::NovaEmpresa::de_formulario(nfe_db::empresas::FormularioEmpresa {
        crt: 3,
        ..comum::formulario_empresa("11.222.333/0001-81")
    })
    .unwrap();
    banco.atualizar_empresa(id, &crt3).await.unwrap();
    let erro = banco.pacote_de(&[id]).await.unwrap_err().to_string();
    assert!(
        erro.contains("11.222.333/0001-81") && erro.contains("produto P1: CST do ICMS"),
        "{erro}"
    );
    assert!(erro.ends_with("corrija o cadastro antes de exportar"), "{erro}");
}

/// O pacote de `id` exportado de `origem`.
async fn pacote_de(origem: &Banco, id: i64) -> nfe_db::pacote::Pacote {
    origem.pacote_de(&[id]).await.unwrap()
}

fn cnpjs(pacote: &nfe_db::pacote::Pacote) -> Vec<String> {
    pacote
        .empresas
        .iter()
        .map(|e| nfe_core::Cnpj::parse(&e.emitente.cnpj).unwrap().as_str().to_owned())
        .collect()
}

/// CA6: a prévia mostra "já existe" e "nova", com as contagens de cada uma.
#[tokio::test]
async fn ca6_previa_nova_e_ja_existe() {
    let (origem, a, b) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    origem.cadastrar_produto(b, &produto("X", "1")).await.unwrap();
    let pacote = origem.pacote_de(&[a, b]).await.unwrap();

    // O destino só tem a primeira empresa, desativada: ainda conta como "já existe".
    let destino = Banco::em_memoria().await.unwrap();
    let ja = destino
        .cadastrar_empresa(
            &nfe_db::empresas::NovaEmpresa::de_formulario(comum::formulario_empresa("11.222.333/0001-81")).unwrap(),
        )
        .await
        .unwrap();
    destino.desativar_empresa(ja.id).await.unwrap();

    let previa = destino.previa_importacao(&pacote).await.unwrap();
    let resumo: Vec<_> = previa
        .iter()
        .map(|i| (i.cnpj.as_str(), i.produtos, i.destinatarios, i.ja_existe))
        .collect();
    assert_eq!(
        resumo,
        [("11222333000181", 3, 2, true), ("12ABC34501DE35", 1, 0, false)]
    );
    assert_eq!(previa[0].razao_social, "EMPRESA TESTE LTDA");
    assert_eq!(previa[0].ambiente, Ambiente::Homologacao);
}

/// Casos de borda: o pacote sem empresas e o CNPJ repetido são recusados na abertura.
#[tokio::test]
async fn previa_recusa_cnpj_repetido_e_pacote_vazio() {
    let (origem, a, _) = banco_com_empresas().await;
    let destino = Banco::em_memoria().await.unwrap();
    let vazio = nfe_db::pacote::Pacote::default();
    let e = destino.previa_importacao(&vazio).await.unwrap_err();
    assert!(e.to_string().contains("não tem empresas"), "{e}");

    let mut repetido = pacote_de(&origem, a).await;
    let mut outra = repetido.empresas[0].clone();
    outra.emitente.cnpj = "11.222.333/0001-81".into();
    repetido.empresas.push(outra);
    let e = destino.previa_importacao(&repetido).await.unwrap_err();
    assert!(e.to_string().contains("mais de uma vez"), "{e}");
    assert!(destino.empresas(true).await.unwrap().is_empty());
}

/// R6: a empresa nova entra com a situação de cada item, a numeração de cada ambiente e a marca.
#[tokio::test]
async fn importa_nova_com_situacao_e_numeracao_de_cada_ambiente() {
    let (origem, a, _) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    origem
        .alterar_numeracao(
            a,
            Ambiente::Producao,
            Numeracao {
                serie: 3,
                proximo_numero: 7,
            },
        )
        .await
        .unwrap();
    let d = origem.destinatarios(a, false).await.unwrap()[0].id;
    origem.desativar_destinatario(d).await.unwrap();
    let pacote = pacote_de(&origem, a).await;

    let destino = Banco::em_memoria().await.unwrap();
    let importadas = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    assert_eq!(importadas.len(), 1);
    assert!(importadas[0].criada);
    assert_eq!((importadas[0].produtos, importadas[0].destinatarios), (3, 2));

    let empresa = &destino.empresas(false).await.unwrap()[0];
    assert!(empresa.conferir_numeracao);
    assert_eq!(empresa.ambiente, Ambiente::Homologacao);
    assert_eq!(
        destino.numeracao(empresa.id, Ambiente::Homologacao).await.unwrap(),
        Numeracao {
            serie: 1,
            proximo_numero: 42
        }
    );
    assert_eq!(
        destino.numeracao(empresa.id, Ambiente::Producao).await.unwrap(),
        Numeracao {
            serie: 3,
            proximo_numero: 7
        }
    );
    let produtos: Vec<_> = destino
        .produtos(empresa.id, true)
        .await
        .unwrap()
        .into_iter()
        .map(|p| (p.codigo, p.preco_e4, p.ativo))
        .collect();
    assert_eq!(
        produtos,
        [
            ("A".into(), 100_000, true),
            ("B".into(), 205_000, true),
            ("C".into(), 1, false)
        ]
    );
    let ativos: Vec<_> = destino
        .destinatarios(empresa.id, true)
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.ativo)
        .collect();
    assert_eq!(ativos.iter().filter(|a| **a).count(), 1);
    assert_eq!(ativos.len(), 2);
    // O pacote do destino é o mesmo da origem: nada se perdeu no caminho.
    assert_eq!(destino.pacote_de(&[empresa.id]).await.unwrap(), pacote);
}

/// CA10 (banco): a empresa que estava em Produção entra em Produção e marcada.
#[tokio::test]
async fn ca10_entra_em_producao_e_marcada() {
    let (origem, a, _) = banco_com_empresas().await;
    let mut pacote = pacote_de(&origem, a).await;
    pacote.empresas[0].ambiente = Ambiente::Producao;
    let destino = Banco::em_memoria().await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let empresa = &destino.empresas(false).await.unwrap()[0];
    assert_eq!(empresa.ambiente, Ambiente::Producao);
    assert!(empresa.conferir_numeracao);
}

/// CA7 (banco): com a marca, a reserva do número é recusada, mesmo com a numeração certa.
#[tokio::test]
async fn ca7_reserva_recusada_com_a_marca() {
    let (origem, a, _) = banco_com_empresas().await;
    let pacote = pacote_de(&origem, a).await;
    let destino = Banco::em_memoria().await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let id = destino.empresas(false).await.unwrap()[0].id;
    let dados = nfe_db::notas::DadosTentativa {
        destinatario_nome: "Maria",
        valor_total_centavos: 100,
        emitida_em: "2026-12-19T10:00:00-03:00",
        chave: "35261211222333000181550010000000011000000010",
        formulario: "{}",
        nfe_assinada: "<NFe/>",
    };
    let erro = destino
        .reservar_numero(id, Ambiente::Homologacao, 1, 1, &dados)
        .await
        .unwrap_err();
    assert_eq!(erro.to_string(), nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO);
    assert_eq!(
        destino.numeracao(id, Ambiente::Homologacao).await.unwrap(),
        Numeracao::INICIAL
    );
}

fn dados_da_nota(chave: &'static str) -> nfe_db::notas::DadosTentativa<'static> {
    nfe_db::notas::DadosTentativa {
        chave,
        nfe_assinada: "<NFe>assinada</NFe>",
        destinatario_nome: "Cliente",
        valor_total_centavos: 10_000,
        emitida_em: "2026-12-10T10:00:00-03:00",
        formulario: "{}",
    }
}

/// Emite uma nota autorizada no ambiente atual do emitente.
async fn emitir(banco: &Banco, empresa: i64, chave: &'static str) {
    let ambiente = banco.empresa(empresa).await.unwrap().ambiente;
    let n = banco.numeracao(empresa, ambiente).await.unwrap();
    let (nota, tentativa) = banco
        .reservar_numero(empresa, ambiente, n.serie, n.proximo_numero, &dados_da_nota(chave))
        .await
        .unwrap();
    let desfecho = nfe_db::notas::Desfecho::Autorizada {
        chave: chave.into(),
        protocolo: "135260000000001".into(),
        c_stat: 100,
        x_motivo: "Autorizado o uso da NF-e".into(),
        proc_nfe: "<nfeProc/>".into(),
    };
    banco
        .registrar_desfecho(nota, tentativa, &[], &desfecho, "nfe_enviada")
        .await
        .unwrap();
}

/// Quantas empresas, produtos e destinatários o banco tem.
async fn contagens(banco: &Banco) -> (usize, usize, usize) {
    let empresas = banco.empresas(true).await.unwrap();
    let mut produtos = 0;
    let mut destinatarios = 0;
    for e in &empresas {
        produtos += banco.produtos(e.id, true).await.unwrap().len();
        destinatarios += banco.destinatarios(e.id, true).await.unwrap().len();
    }
    (empresas.len(), produtos, destinatarios)
}

/// CA11: a empresa que já existe em Produção, 2/300, continua assim e sem marca; `A` passa a
/// 12,00 e inativo, `C` é criado e `B`, que só existe no destino, fica como estava.
#[tokio::test]
async fn ca11_mantem_ambiente_numeracao_e_produto_que_so_existe_no_destino() {
    let (destino, id, _) = banco_com_empresas().await;
    destino.cadastrar_produto(id, &produto("A", "10")).await.unwrap();
    let b = destino.cadastrar_produto(id, &produto("B", "5")).await.unwrap();
    destino
        .ativar_producao(
            id,
            Numeracao {
                serie: 2,
                proximo_numero: 300,
            },
            107,
        )
        .await
        .unwrap();
    emitir(&destino, id, "35261211222333000181550020000003001000003001").await;
    let notas_antes = destino.notas(id, Ambiente::Producao).await.unwrap();

    // O arquivo vem de uma máquina em Homologação, com `A` a 12,00 e inativo e um produto `C`.
    let (origem, oid, _) = banco_com_empresas().await;
    let a = origem.cadastrar_produto(oid, &produto("A", "12,00")).await.unwrap();
    origem.desativar_produto(a.id).await.unwrap();
    origem.cadastrar_produto(oid, &produto("C", "7")).await.unwrap();
    let mut pacote = pacote_de(&origem, oid).await;
    pacote.empresas[0].emitente.razao_social = "NOVA RAZÃO LTDA".into();

    let importadas = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    assert!(!importadas[0].criada);

    let empresa = destino.empresa(id).await.unwrap();
    assert_eq!(empresa.ambiente, Ambiente::Producao);
    assert!(!empresa.conferir_numeracao);
    assert_eq!(empresa.razao_social, "NOVA RAZÃO LTDA");
    assert_eq!(
        destino.numeracao(id, Ambiente::Producao).await.unwrap(),
        Numeracao {
            serie: 2,
            proximo_numero: 301
        }
    );
    let produtos: Vec<_> = destino
        .produtos(id, true)
        .await
        .unwrap()
        .into_iter()
        .map(|p| (p.codigo, p.preco_e4, p.ativo))
        .collect();
    assert_eq!(
        produtos,
        [
            ("A".into(), 120_000, false),
            ("B".into(), 50_000, true),
            ("C".into(), 70_000, true)
        ]
    );
    assert_eq!(destino.produto(b.id).await.unwrap(), b);
    // Nenhuma nota muda.
    assert_eq!(destino.notas(id, Ambiente::Producao).await.unwrap(), notas_antes);
}

/// CA12: a empresa desativada no destino volta ativa, com as notas que já tinha.
#[tokio::test]
async fn ca12_desativada_volta_ativa_com_as_notas() {
    let (destino, id, _) = banco_com_empresas().await;
    emitir(&destino, id, "35261211222333000181550010000000011000000011").await;
    destino.desativar_empresa(id).await.unwrap();
    let notas_antes = destino.notas(id, Ambiente::Homologacao).await.unwrap();
    assert_eq!(notas_antes.len(), 1);

    let (origem, oid, _) = banco_com_empresas().await;
    let pacote = pacote_de(&origem, oid).await;
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();

    let empresa = destino.empresa(id).await.unwrap();
    assert!(empresa.ativa);
    assert!(!empresa.conferir_numeracao);
    assert_eq!(destino.notas(id, Ambiente::Homologacao).await.unwrap(), notas_antes);
}

/// CA14: importar o mesmo arquivo duas vezes não duplica nada.
#[tokio::test]
async fn ca14_importar_duas_vezes_nao_duplica() {
    let (origem, a, b) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    origem
        .cadastrar_destinatario(b, &destinatario("529.982.247-25"))
        .await
        .unwrap();
    let pacote = origem.pacote_de(&[a, b]).await.unwrap();

    let destino = Banco::em_memoria().await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let depois_da_primeira = contagens(&destino).await;
    assert_eq!(depois_da_primeira, (2, 3, 3));
    let segunda = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    assert!(segunda.iter().all(|i| !i.criada));
    assert_eq!(contagens(&destino).await, depois_da_primeira);
    // A segunda importação não tira a marca da primeira.
    assert!(
        destino
            .empresas(false)
            .await
            .unwrap()
            .iter()
            .all(|e| e.conferir_numeracao)
    );
}

/// CA13: um NCM inválido num produto da segunda empresa desfaz tudo, e a mensagem cita a empresa
/// e o código do produto.
#[tokio::test]
async fn ca13_ncm_invalido_na_segunda_desfaz_tudo() {
    let (origem, a, b) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    origem.cadastrar_produto(b, &produto("XYZ", "1")).await.unwrap();
    let mut pacote = origem.pacote_de(&[a, b]).await.unwrap();
    pacote.empresas[1].produtos[0].formulario.ncm = "1234".into();

    let destino = Banco::em_memoria().await.unwrap();
    let erro = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap_err();
    let mensagem = erro.to_string();
    assert!(
        mensagem.starts_with("empresa 12.ABC.345/01DE-35 (EMPRESA TESTE LTDA), produto XYZ: NCM"),
        "{mensagem}"
    );
    assert_eq!(contagens(&destino).await, (0, 0, 0));
    assert!(destino.auditoria(10).await.unwrap().is_empty());
}

/// R10: o código repetido dentro da mesma empresa é recusado, sem gravar nada.
#[tokio::test]
async fn codigo_repetido_dentro_da_empresa() {
    let (origem, a, _) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    let mut pacote = pacote_de(&origem, a).await;
    pacote.empresas[0].produtos[1].formulario.codigo = " A ".into();
    let destino = Banco::em_memoria().await.unwrap();
    let erro = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap_err();
    assert!(
        erro.to_string().contains("produto A: código repetido no arquivo"),
        "{erro}"
    );
    assert_eq!(contagens(&destino).await, (0, 0, 0));
}

/// R10: o destinatário inválido cita o documento.
#[tokio::test]
async fn destinatario_invalido_cita_o_documento() {
    let (origem, a, _) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    let mut pacote = pacote_de(&origem, a).await;
    pacote.empresas[0].destinatarios[0].formulario.codigo_municipio = "9999999".into();
    let documento = pacote.empresas[0].destinatarios[0].formulario.documento.clone();
    let destino = Banco::em_memoria().await.unwrap();
    let erro = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap_err();
    assert!(
        erro.to_string().starts_with(&format!(
            "empresa 11.222.333/0001-81 (EMPRESA TESTE LTDA), destinatário {documento}: "
        )),
        "{erro}"
    );
    // O emitente inválido também é citado.
    let mut pacote = pacote_de(&origem, a).await;
    pacote.empresas[0].emitente.ie = "123".into();
    let erro = destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap_err();
    assert!(erro.to_string().contains(", emitente: "), "{erro}");
    assert_eq!(contagens(&destino).await, (0, 0, 0));
}

/// R11: um `empresa_importada` por empresa, com as contagens; só as marcadas são gravadas.
#[tokio::test]
async fn audita_empresa_importada_com_as_contagens() {
    let (origem, a, b) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    let pacote = origem.pacote_de(&[a, b]).await.unwrap();

    let destino = Banco::em_memoria().await.unwrap();
    // Só a primeira marcada.
    destino
        .importar_empresas(&pacote, &["11.222.333/0001-81".into()])
        .await
        .unwrap();
    assert_eq!(contagens(&destino).await, (1, 3, 2));
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let importadas: Vec<_> = destino
        .auditoria(100)
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.1 == "empresa_importada")
        .map(|r| r.3.unwrap())
        .collect();
    assert_eq!(
        importadas,
        [
            "criada; 0 produtos, 0 destinatários",
            "atualizada; 3 produtos, 2 destinatários",
            "criada; 3 produtos, 2 destinatários"
        ]
    );
    // CNPJ fora do arquivo e nenhuma marcada são recusados.
    assert!(
        destino
            .importar_empresas(&pacote, &["11.444.777/0001-61".into()])
            .await
            .is_err()
    );
    assert!(destino.importar_empresas(&pacote, &[]).await.is_err());
}

/// Restrição de desempenho: 5 empresas com 10.000 produtos em menos de 10 s (rodar à mão em
/// release: `cargo test --release -p nfe-db --test transferencia -- --ignored`).
#[tokio::test]
#[ignore]
async fn desempenho_5_empresas_10_mil_produtos() {
    let (origem, a, _) = banco_com_empresas().await;
    let mut pacote = pacote_de(&origem, a).await;
    let modelo = nfe_db::pacote::ProdutoExportado {
        formulario: formulario_produto(),
        ativo: true,
    };
    let base = pacote.empresas[0].clone();
    pacote.empresas.clear();
    for (i, cnpj) in [
        "11222333000181",
        "11444777000161",
        "12ABC34501DE35",
        "34028316000103",
        "60701190000104",
    ]
    .into_iter()
    .enumerate()
    {
        let mut e = base.clone();
        e.emitente.cnpj = cnpj.into();
        e.produtos = (0..2_000)
            .map(|n| {
                let mut p = modelo.clone();
                p.formulario.codigo = format!("{i}-{n}");
                p
            })
            .collect();
        pacote.empresas.push(e);
    }
    let destino = Banco::em_memoria().await.unwrap();
    let inicio = std::time::Instant::now();
    destino.previa_importacao(&pacote).await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let tempo = inicio.elapsed();
    assert_eq!(contagens(&destino).await.1, 10_000);
    assert!(tempo < std::time::Duration::from_secs(10), "{tempo:?}");
}

/// Importa o emitente `a` de uma origem com numeração de Homologação 1/42; devolve o banco de
/// destino e o id da empresa importada, marcada.
async fn importada_marcada() -> (Banco, i64) {
    let (origem, a, _) = banco_com_empresas().await;
    emitente_da_ca1(&origem, a).await;
    let pacote = pacote_de(&origem, a).await;
    let destino = Banco::em_memoria().await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let id = destino.empresas(false).await.unwrap()[0].id;
    (destino, id)
}

const SERIE_1_50: Numeracao = Numeracao {
    serie: 1,
    proximo_numero: 50,
};

/// CA8: conferir 1/50 grava a numeração do ambiente atual, tira a marca e libera a reserva.
#[tokio::test]
async fn ca8_conferir_grava_e_tira_a_marca() {
    let (destino, id) = importada_marcada().await;
    let empresa = destino
        .conferir_numeracao_importada(id, SERIE_1_50, None)
        .await
        .unwrap();
    assert!(!empresa.conferir_numeracao);
    assert_eq!(destino.numeracao(id, Ambiente::Homologacao).await.unwrap(), SERIE_1_50);
    let registro = destino.auditoria(1).await.unwrap().remove(0);
    assert_eq!(registro.1, "numeracao_conferida");
    assert_eq!(
        registro.3.as_deref(),
        Some("ambiente homologacao; série 1; próximo número 50")
    );
    // A emissão volta: a reserva do número passa.
    emitir(&destino, id, "35261211222333000181550010000000501000000501").await;
    assert_eq!(
        destino
            .numeracao(id, Ambiente::Homologacao)
            .await
            .unwrap()
            .proximo_numero,
        51
    );
}

/// CA9: mudar a numeração pelo cadastro não tira a marca.
#[tokio::test]
async fn ca9_alterar_numeracao_mantem_a_marca() {
    let (destino, id) = importada_marcada().await;
    destino
        .alterar_numeracao(id, Ambiente::Homologacao, SERIE_1_50)
        .await
        .unwrap();
    assert!(destino.empresa(id).await.unwrap().conferir_numeracao);
    let erro = destino
        .reservar_numero(id, Ambiente::Homologacao, 1, 50, &dados_da_nota("x"))
        .await
        .unwrap_err();
    assert_eq!(erro.to_string(), nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO);
}

/// R7: o número não desce abaixo do que veio no arquivo; a série e o número fora da faixa são
/// recusados; a marca fica.
#[tokio::test]
async fn conferir_recusa_numero_menor_que_o_do_arquivo() {
    let (destino, id) = importada_marcada().await;
    for errada in [
        Numeracao {
            serie: 1,
            proximo_numero: 41,
        },
        Numeracao {
            serie: 890,
            proximo_numero: 50,
        },
        Numeracao {
            serie: 1,
            proximo_numero: 0,
        },
    ] {
        assert!(matches!(
            destino.conferir_numeracao_importada(id, errada, None).await,
            Err(ErroBanco::Regra(_))
        ));
    }
    assert!(destino.empresa(id).await.unwrap().conferir_numeracao);
    // O mesmo número do arquivo é aceito.
    let mesma = Numeracao {
        serie: 1,
        proximo_numero: 42,
    };
    destino.conferir_numeracao_importada(id, mesma, None).await.unwrap();
}

/// R7: sem a marca, não há o que conferir; em Produção, só com o status 107.
#[tokio::test]
async fn conferir_sem_marca_recusa() {
    let (destino, id, _) = banco_com_empresas().await;
    let erro = destino
        .conferir_numeracao_importada(id, SERIE_1_50, None)
        .await
        .unwrap_err();
    assert!(erro.to_string().contains("já foi conferida"), "{erro}");

    let (origem, a, _) = banco_com_empresas().await;
    let mut pacote = pacote_de(&origem, a).await;
    pacote.empresas[0].ambiente = Ambiente::Producao;
    let destino = Banco::em_memoria().await.unwrap();
    destino.importar_empresas(&pacote, &cnpjs(&pacote)).await.unwrap();
    let id = destino.empresas(false).await.unwrap()[0].id;
    for c_stat in [None, Some(108)] {
        assert!(
            destino
                .conferir_numeracao_importada(id, SERIE_1_50, c_stat)
                .await
                .is_err()
        );
    }
    assert!(destino.empresa(id).await.unwrap().conferir_numeracao);
    destino
        .conferir_numeracao_importada(id, SERIE_1_50, Some(107))
        .await
        .unwrap();
    assert_eq!(destino.numeracao(id, Ambiente::Producao).await.unwrap(), SERIE_1_50);
    assert_eq!(
        destino.auditoria(1).await.unwrap()[0].3.as_deref(),
        Some("ambiente producao; série 1; próximo número 50; status cStat 107")
    );
}
