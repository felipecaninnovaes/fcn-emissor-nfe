//! Arquivo `.nfeemp` da exportação de empresas (spec 0021, R3, R4; ADR 0015).
//!
//! O conteúdo vai cifrado com uma senha que o operador escolhe na hora, nunca a senha mestra. A
//! cifra é a do [`Cofre`] (Argon2id e AES-256-GCM com contexto), sem mudar o `cofre.rs`: o
//! cabeçalho do cofre (sal, parâmetros e verificador, sem segredo) vai em claro no arquivo.
//!
//! Os bytes, em ordem: o identificador [`IDENTIFICADOR`], a versão do formato (`u16`, big-endian),
//! o tamanho do cabeçalho (`u32`, big-endian), o [`CabecalhoCofre`] em JSON, `nonce ‖ conteúdo
//! cifrado` e o SHA-256 de tudo o que vem antes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use nfe_core::Crt;

use crate::cofre::{CabecalhoCofre, Cofre, ErroCofre};
use crate::destinatarios::{Destinatario, FormularioDestinatario};
use crate::empresas::{Ambiente, Empresa, Endereco, FormularioEmpresa};
use crate::produtos::{FormularioProduto, Produto};

/// Começo de todo arquivo `.nfeemp`.
pub const IDENTIFICADOR: &[u8; 10] = b"FCN-NFEEMP";
/// Versão do formato que esta versão do app grava e a maior que ela lê.
pub const VERSAO: u16 = 1;
/// Maior arquivo aceito (R4).
pub const TAMANHO_MAXIMO: u64 = 50 * 1024 * 1024;
/// Extensão do arquivo, sem o ponto.
pub const EXTENSAO: &str = "nfeemp";
/// Contexto (AAD) do conteúdo; o cabeçalho em JSON vem depois, para um cabeçalho trocado não decifrar.
const CONTEXTO: &str = "fcn-emissor-nfe:empresas:v1:";
const TAM_SHA: usize = 32;
/// Identificador, versão e tamanho do cabeçalho.
const TAM_PREFIXO: usize = IDENTIFICADOR.len() + 2 + 4;

/// O que o arquivo leva (R2): uma entrada por empresa marcada.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pacote {
    pub empresas: Vec<EmpresaExportada>,
}

/// Uma empresa no arquivo. Os cadastros vão como os formulários do diálogo: a importação passa
/// cada um pelas mesmas validações (R10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpresaExportada {
    pub emitente: FormularioEmpresa,
    /// Ambiente na origem; a empresa nova entra nele (R6).
    pub ambiente: Ambiente,
    #[serde(default)]
    pub aliquotas_sn_alteradas_em: Option<String>,
    #[serde(default)]
    pub p_cred_sn_alterado_em: Option<String>,
    /// Só os ambientes que têm numeração gravada na origem.
    #[serde(default)]
    pub numeracoes: Vec<NumeracaoExportada>,
    #[serde(default)]
    pub produtos: Vec<ProdutoExportado>,
    #[serde(default)]
    pub destinatarios: Vec<DestinatarioExportado>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NumeracaoExportada {
    pub ambiente: Ambiente,
    pub serie: u16,
    pub proximo_numero: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProdutoExportado {
    pub formulario: FormularioProduto,
    pub ativo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinatarioExportado {
    pub formulario: FormularioDestinatario,
    pub ativo: bool,
}

/// Inverso de `nfe_core::decimal_e4`: décimos de milésimo em texto com vírgula, sem zeros à
/// direita (`125000` → `"12,5"`, `100000` → `"10"`).
pub fn texto_e4(valor: u64) -> String {
    let inteira = valor / 10_000;
    let fracao = valor % 10_000;
    if fracao == 0 {
        return inteira.to_string();
    }
    let casas = format!("{fracao:04}");
    format!("{inteira},{}", casas.trim_end_matches('0'))
}

fn texto_e4_opcional(valor: Option<u32>) -> Option<String> {
    valor.map(|v| texto_e4(u64::from(v)))
}

/// O emitente gravado como o formulário do cadastro, para a importação validar como o diálogo.
pub fn formulario_empresa(e: &Empresa) -> FormularioEmpresa {
    let Endereco {
        logradouro,
        numero,
        complemento,
        bairro,
        codigo_municipio,
        uf,
        cep,
        ..
    } = &e.endereco;
    FormularioEmpresa {
        cnpj: e.cnpj.as_str().to_owned(),
        razao_social: e.razao_social.clone(),
        nome_fantasia: e.nome_fantasia.clone(),
        logradouro: logradouro.clone(),
        numero: numero.clone(),
        complemento: complemento.clone(),
        bairro: bairro.clone(),
        codigo_municipio: codigo_municipio.as_str().to_owned(),
        uf: uf.sigla().to_owned(),
        cep: cep.as_str().to_owned(),
        telefone: e.telefone.clone(),
        email: e.email.clone(),
        ie: e.ie.as_str().to_owned(),
        crt: e.crt.codigo(),
        aliquota_ibs_simples: texto_e4_opcional(e.p_ibs_sn_e4),
        aliquota_cbs_simples: texto_e4_opcional(e.p_cbs_sn_e4),
        credito_icms_simples: texto_e4_opcional(e.p_cred_sn_e4),
        dispensa_ibs_cbs_simples: e.dispensa_ibs_cbs_sn,
    }
}

/// O produto gravado como o formulário do cadastro. Vai o grupo de ICMS do `crt` atual do
/// emitente, o mesmo que o diálogo grava (spec 0013, R8).
pub fn formulario_produto(p: &Produto, crt: Crt) -> FormularioProduto {
    let t = &p.tributacao;
    let mut f = FormularioProduto {
        codigo: p.codigo.clone(),
        descricao: p.descricao.clone(),
        ncm: p.ncm.as_str().to_owned(),
        unidade: p.unidade.clone(),
        preco: texto_e4(p.preco_e4),
        atividade_simples: Some(p.atividade_simples.codigo().to_owned()),
        origem: Some(t.origem.codigo().to_owned()),
        cfop_interno: Some(t.cfop_interno.as_str().to_owned()),
        cfop_interestadual: Some(t.cfop_interestadual.as_str().to_owned()),
        c_benef: t.c_benef.as_ref().map(|c| c.as_str().to_owned()),
        cst_ibs_cbs: Some(t.cst_ibs_cbs.codigo().to_owned()),
        c_class_trib: Some(t.c_class_trib.as_str().to_owned()),
        reducao_aliquota_ibs_cbs: texto_e4_opcional(t.p_red_aliq_e4),
        informacoes_adicionais: p.informacoes_adicionais.clone(),
        ..Default::default()
    };
    match crt {
        Crt::RegimeNormal => {
            if let Some(n) = &t.icms_normal {
                f.cst_icms = Some(n.cst.codigo().to_owned());
                f.aliquota_icms = texto_e4_opcional(n.p_icms_e4);
                f.reducao_base = texto_e4_opcional(n.p_red_bc_e4);
                f.percentual_diferido = texto_e4_opcional(n.p_dif_e4);
            }
        }
        Crt::SimplesNacional | Crt::SimplesExcessoSublimite | Crt::Mei => {
            f.csosn = t.csosn.map(|c| c.codigo().to_owned());
        }
    }
    f
}

/// O destinatário gravado como o formulário do cadastro.
pub fn formulario_destinatario(d: &Destinatario) -> FormularioDestinatario {
    let e = &d.endereco;
    FormularioDestinatario {
        documento: d.documento.clone(),
        nome: d.nome.clone(),
        ind_ie_dest: d.ind_ie_dest,
        ie: d.ie.as_ref().map(|ie| ie.as_str().to_owned()),
        email: d.email.clone(),
        telefone: d.telefone.clone(),
        logradouro: e.logradouro.clone(),
        numero: e.numero.clone(),
        complemento: e.complemento.clone(),
        bairro: e.bairro.clone(),
        codigo_municipio: e.codigo_municipio.as_str().to_owned(),
        uf: e.uf.sigla().to_owned(),
        cep: e.cep.as_str().to_owned(),
    }
}

/// Cada falha de abertura tem a sua mensagem (R4, CA5). As da senha falam da senha da exportação,
/// nunca da senha mestra.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErroPacote {
    #[error("o arquivo está vazio")]
    Vazio,
    #[error("o arquivo passa de 50 MB; não é uma exportação de empresas")]
    Grande,
    #[error("o arquivo não é uma exportação de empresas do FCN Emissor NF-e")]
    OutroFormato,
    #[error("o arquivo é de uma versão mais nova do app (formato {0}); atualize o app para abri-lo")]
    VersaoNova(u16),
    #[error("o arquivo está corrompido ou incompleto")]
    Corrompido,
    #[error("senha da exportação: incorreta")]
    SenhaIncorreta,
    #[error("senha da exportação: muito curta (mínimo 10 caracteres)")]
    SenhaCurta,
    #[error("senha da exportação: fácil de adivinhar (só números, sequência ou palavra comum); use uma frase")]
    SenhaFraca,
    /// A senha da exportação abre o cofre desta máquina: quem recebesse o arquivo e a senha
    /// poderia abrir o banco inteiro, com os certificados.
    #[error("senha da exportação: não pode ser a senha mestra; use outra frase")]
    SenhaMestra,
    /// O JSON decifrado não é o que esta versão lê. A mensagem não leva o conteúdo.
    #[error("o conteúdo do arquivo não é válido para esta versão do app")]
    Conteudo,
    #[error("falha ao cifrar ou decifrar o arquivo: {0}")]
    Interno(String),
}

/// Na gravação: as regras da senha do cofre com as mensagens da senha da exportação.
fn erro_ao_criar(e: ErroCofre) -> ErroPacote {
    match e {
        ErroCofre::SenhaCurta => ErroPacote::SenhaCurta,
        ErroCofre::SenhaFraca => ErroPacote::SenhaFraca,
        outro => ErroPacote::Interno(outro.to_string()),
    }
}

/// Contexto (AAD) do conteúdo: o rótulo do formato seguido do cabeçalho em JSON.
fn contexto(cabecalho_json: &[u8]) -> Result<String, ErroPacote> {
    let cabecalho = std::str::from_utf8(cabecalho_json).map_err(|_| ErroPacote::Corrompido)?;
    Ok(format!("{CONTEXTO}{cabecalho}"))
}

/// Cifra o pacote com a senha da exportação (Argon2id com os parâmetros do cofre). Recusa a senha
/// que abre o cofre `mestra` (a senha mestra desta máquina). As derivações rodam fora do executor,
/// como a abertura do cofre.
pub async fn gravar(pacote: &Pacote, senha: String, mestra: &CabecalhoCofre) -> Result<Vec<u8>, ErroPacote> {
    // Assume o buffer da senha: zerado quando a derivação terminar.
    let senha = Zeroizing::new(senha);
    let mestra = mestra.clone();
    let (cofre, _) = tokio::task::spawn_blocking(move || {
        if Cofre::abrir(&senha, &mestra).is_ok() {
            return Err(ErroPacote::SenhaMestra);
        }
        Cofre::criar(&senha).map_err(erro_ao_criar)
    })
    .await
    .map_err(|e| ErroPacote::Interno(e.to_string()))??;
    gravar_com(pacote, &cofre)
}

/// Monta o arquivo com um cofre já criado.
pub(crate) fn gravar_com(pacote: &Pacote, cofre: &Cofre) -> Result<Vec<u8>, ErroPacote> {
    let conteudo = Zeroizing::new(serde_json::to_vec(pacote).map_err(|e| ErroPacote::Interno(e.to_string()))?);
    let cabecalho = serde_json::to_vec(cofre.cabecalho()).map_err(|e| ErroPacote::Interno(e.to_string()))?;
    let tamanho = u32::try_from(cabecalho.len()).map_err(|e| ErroPacote::Interno(e.to_string()))?;
    let cifrado = cofre
        .cifrar(&conteudo, &contexto(&cabecalho)?)
        .map_err(|e| ErroPacote::Interno(e.to_string()))?;
    let mut bytes = Vec::with_capacity(TAM_PREFIXO + cabecalho.len() + cifrado.len() + TAM_SHA);
    bytes.extend_from_slice(IDENTIFICADOR);
    bytes.extend_from_slice(&VERSAO.to_be_bytes());
    bytes.extend_from_slice(&tamanho.to_be_bytes());
    bytes.extend_from_slice(&cabecalho);
    bytes.extend_from_slice(&cifrado);
    let sha = Sha256::digest(&bytes);
    bytes.extend_from_slice(&sha);
    Ok(bytes)
}

/// Confere o tamanho do arquivo antes de ler ou derivar qualquer coisa (R4).
pub fn conferir_tamanho(tamanho: u64) -> Result<(), ErroPacote> {
    match tamanho {
        0 => Err(ErroPacote::Vazio),
        t if t > TAMANHO_MAXIMO => Err(ErroPacote::Grande),
        _ => Ok(()),
    }
}

/// Abre o arquivo. Confere nesta ordem, cada passo com o seu erro: vazio ou maior que 50 MB,
/// identificador, versão, SHA-256, derivação da chave, verificador (senha), decifrar e JSON.
pub async fn ler(bytes: Vec<u8>, senha: String) -> Result<Pacote, ErroPacote> {
    let senha = Zeroizing::new(senha);
    conferir_tamanho(bytes.len() as u64)?;
    if !bytes.starts_with(IDENTIFICADOR) {
        return Err(ErroPacote::OutroFormato);
    }
    if bytes.len() < TAM_PREFIXO + TAM_SHA {
        return Err(ErroPacote::Corrompido);
    }
    let versao = u16::from_be_bytes([bytes[10], bytes[11]]);
    if versao > VERSAO {
        return Err(ErroPacote::VersaoNova(versao));
    }
    if versao == 0 {
        return Err(ErroPacote::Corrompido);
    }
    let (corpo, sha) = bytes.split_at(bytes.len() - TAM_SHA);
    if Sha256::digest(corpo).as_slice() != sha {
        return Err(ErroPacote::Corrompido);
    }
    let tamanho = u32::from_be_bytes([corpo[12], corpo[13], corpo[14], corpo[15]]) as usize;
    let resto = &corpo[TAM_PREFIXO..];
    if tamanho > resto.len() {
        return Err(ErroPacote::Corrompido);
    }
    let (cabecalho_json, cifrado) = resto.split_at(tamanho);
    let cabecalho: CabecalhoCofre = serde_json::from_slice(cabecalho_json).map_err(|_| ErroPacote::Corrompido)?;
    let contexto = contexto(cabecalho_json)?;
    let cofre = tokio::task::spawn_blocking(move || Cofre::abrir(&senha, &cabecalho))
        .await
        .map_err(|e| ErroPacote::Interno(e.to_string()))?
        .map_err(|e| match e {
            ErroCofre::SenhaIncorreta => ErroPacote::SenhaIncorreta,
            _ => ErroPacote::Corrompido,
        })?;
    let conteudo = cofre.decifrar(cifrado, &contexto).map_err(|_| ErroPacote::Corrompido)?;
    serde_json::from_slice(&conteudo).map_err(|_| ErroPacote::Conteudo)
}

#[cfg(test)]
pub(crate) mod testes {
    use super::*;
    use crate::cofre::testes::cofre_rapido;

    const SENHA: &str = "café com notas";

    /// Um pacote mínimo, montado à mão.
    pub(crate) fn pacote() -> Pacote {
        Pacote {
            empresas: vec![EmpresaExportada {
                emitente: FormularioEmpresa {
                    cnpj: "11222333000181".into(),
                    razao_social: "EMPRESA SIGILOSA LTDA".into(),
                    logradouro: "Rua das Flores".into(),
                    numero: "100".into(),
                    bairro: "Centro".into(),
                    codigo_municipio: "3550308".into(),
                    uf: "SP".into(),
                    cep: "01310100".into(),
                    ie: "110042490114".into(),
                    crt: 1,
                    ..Default::default()
                },
                ambiente: Ambiente::Homologacao,
                aliquotas_sn_alteradas_em: None,
                p_cred_sn_alterado_em: None,
                numeracoes: vec![NumeracaoExportada {
                    ambiente: Ambiente::Homologacao,
                    serie: 1,
                    proximo_numero: 42,
                }],
                produtos: vec![ProdutoExportado {
                    formulario: FormularioProduto {
                        codigo: "P1".into(),
                        descricao: "PARAFUSO SECRETO".into(),
                        ncm: "73181500".into(),
                        unidade: "UN".into(),
                        preco: "1,5".into(),
                        ..Default::default()
                    },
                    ativo: true,
                }],
                destinatarios: vec![],
            }],
        }
    }

    /// Arquivo com Argon2 leve: os testes de leitura não precisam do custo de verdade.
    fn arquivo() -> Vec<u8> {
        let (cofre, _) = cofre_rapido(SENHA);
        gravar_com(&pacote(), &cofre).unwrap()
    }

    /// Cabeçalho de um cofre com outra senha mestra.
    fn mestra() -> CabecalhoCofre {
        cofre_rapido("senha-mestra-do-cofre").1
    }

    fn contem(bytes: &[u8], trecho: &str) -> bool {
        bytes.windows(trecho.len()).any(|w| w == trecho.as_bytes())
    }

    async fn erro(bytes: Vec<u8>, senha: &str) -> ErroPacote {
        ler(bytes, senha.into()).await.expect_err("devia recusar")
    }

    #[tokio::test]
    async fn ida_e_volta() {
        assert_eq!(ler(arquivo(), SENHA.into()).await.unwrap(), pacote());
    }

    /// CA3: começa com o identificador e nada do cadastro aparece em claro.
    #[tokio::test]
    async fn ca3_identificador_e_nada_em_claro() {
        let bytes = gravar(&pacote(), SENHA.into(), &mestra()).await.unwrap();
        assert!(bytes.starts_with(b"FCN-NFEEMP"));
        assert_eq!(&bytes[10..12], &VERSAO.to_be_bytes());
        for trecho in [
            "11222333000181",
            "EMPRESA SIGILOSA",
            "PARAFUSO SECRETO",
            "Rua das Flores",
        ] {
            assert!(!contem(&bytes, trecho), "{trecho} em claro");
        }
        assert_eq!(ler(bytes, SENHA.into()).await.unwrap(), pacote());
    }

    /// CA3: só abre com a senha da exportação (a senha mestra é outra senha qualquer).
    #[tokio::test]
    async fn ca3_nao_abre_com_outra_senha() {
        assert_eq!(
            erro(arquivo(), "senha-mestra-do-cofre").await,
            ErroPacote::SenhaIncorreta
        );
    }

    /// CA4: a regra do tamanho do cofre, com a mensagem da senha da exportação.
    #[tokio::test]
    async fn ca4_senha_curta() {
        let e = gravar(&pacote(), "abc-12345".into(), &mestra()).await.unwrap_err();
        assert_eq!(e, ErroPacote::SenhaCurta);
        assert!(e.to_string().starts_with("senha da exportação"), "{e}");
    }

    /// CA4: a senha previsível é recusada como no cofre.
    #[tokio::test]
    async fn ca4_senha_previsivel() {
        for fraca in ["1234567890", "Senha@2026", "empresa2026"] {
            let e = gravar(&pacote(), fraca.into(), &mestra()).await.unwrap_err();
            assert_eq!(e, ErroPacote::SenhaFraca, "{fraca}");
            assert!(e.to_string().contains("senha da exportação"), "{e}");
            assert!(!e.to_string().contains("mestra"), "{e}");
        }
    }

    /// A senha mestra não serve de senha da exportação, nem com as regras do cofre cumpridas.
    #[tokio::test]
    async fn senha_mestra_recusada() {
        let (_, cabecalho) = cofre_rapido(SENHA);
        let e = gravar(&pacote(), SENHA.into(), &cabecalho).await.unwrap_err();
        assert_eq!(e, ErroPacote::SenhaMestra);
        assert!(e.to_string().starts_with("senha da exportação: "), "{e}");
    }

    /// CA5: senha errada.
    #[tokio::test]
    async fn ca5_senha_errada() {
        let e = erro(arquivo(), "outra senha qualquer").await;
        assert_eq!(e.to_string(), "senha da exportação: incorreta");
    }

    /// CA5: um byte trocado no cabeçalho do cofre (no sal) é "corrompido", não "senha incorreta".
    #[tokio::test]
    async fn ca5_byte_trocado_no_cabecalho() {
        let mut bytes = arquivo();
        let i = TAM_PREFIXO + 12;
        bytes[i] ^= 1;
        assert_eq!(erro(bytes, SENHA).await, ErroPacote::Corrompido);
    }

    /// CA5: um byte trocado no conteúdo cifrado, com o SHA-256 refeito: a cifra recusa.
    #[tokio::test]
    async fn ca5_byte_trocado_no_conteudo() {
        let mut bytes = arquivo();
        let n = bytes.len();
        bytes[n - TAM_SHA - 5] ^= 1;
        assert_eq!(erro(bytes.clone(), SENHA).await, ErroPacote::Corrompido);
        // Mesmo com o SHA-256 refeito, o AES-GCM não aceita o conteúdo alterado.
        let corpo = &bytes[..n - TAM_SHA];
        let sha = Sha256::digest(corpo);
        let mut refeito = corpo.to_vec();
        refeito.extend_from_slice(&sha);
        assert_eq!(erro(refeito, SENHA).await, ErroPacote::Corrompido);
    }

    /// CA5: um byte trocado no próprio SHA-256.
    #[tokio::test]
    async fn ca5_byte_trocado_no_sha() {
        let mut bytes = arquivo();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(erro(bytes, SENHA).await, ErroPacote::Corrompido);
    }

    /// CA5: o arquivo truncado.
    #[tokio::test]
    async fn ca5_truncado() {
        let bytes = arquivo();
        for n in [IDENTIFICADOR.len(), TAM_PREFIXO, TAM_PREFIXO + 3, bytes.len() - 1] {
            assert_eq!(
                erro(bytes[..n].to_vec(), SENHA).await,
                ErroPacote::Corrompido,
                "{n} bytes"
            );
        }
    }

    /// CA5: outro identificador (um `.nfemp` do NFS-e, um PDF).
    #[tokio::test]
    async fn ca5_outro_identificador() {
        let mut bytes = arquivo();
        bytes[..10].copy_from_slice(b"FCN-NFSEMP");
        assert_eq!(erro(bytes, SENHA).await, ErroPacote::OutroFormato);
        assert_eq!(
            erro(b"%PDF-1.7 qualquer".to_vec(), SENHA).await,
            ErroPacote::OutroFormato
        );
    }

    /// CA5: versão maior que a suportada pede para atualizar o app.
    #[tokio::test]
    async fn ca5_versao_maior() {
        let mut bytes = arquivo();
        bytes[10..12].copy_from_slice(&2u16.to_be_bytes());
        let e = erro(bytes, SENHA).await;
        assert_eq!(e, ErroPacote::VersaoNova(2));
        assert!(e.to_string().contains("atualize o app"), "{e}");
    }

    #[tokio::test]
    async fn ca5_vazio() {
        assert_eq!(erro(Vec::new(), SENHA).await, ErroPacote::Vazio);
    }

    #[tokio::test]
    async fn ca5_acima_de_50_mb() {
        let mut bytes = arquivo();
        bytes.resize(TAMANHO_MAXIMO as usize + 1, 0);
        assert_eq!(erro(bytes, SENHA).await, ErroPacote::Grande);
    }

    /// Um cabeçalho com custo forjado (e o SHA-256 refeito) não trava o programa.
    #[tokio::test]
    async fn cabecalho_com_custo_forjado() {
        let (cofre, mut cab) = cofre_rapido(SENHA);
        cab.m_cost = 4 * 1024 * 1024;
        let mut bytes = arquivo_com_cabecalho(&cofre, &cab);
        assert_eq!(erro(std::mem::take(&mut bytes), SENHA).await, ErroPacote::Corrompido);
    }

    /// O conteúdo decifrado que não é um pacote: a mensagem não traz o conteúdo.
    #[tokio::test]
    async fn conteudo_que_nao_e_pacote() {
        let (cofre, cab) = cofre_rapido(SENHA);
        let bytes = montar(&cofre, &cab, br#"{"empresas":"CNPJ 11222333000181"}"#);
        let e = erro(bytes, SENHA).await;
        assert_eq!(e, ErroPacote::Conteudo);
        assert!(!e.to_string().contains("11222333000181"));
    }

    /// `texto_e4` é o inverso de `decimal_e4` (e de `aliquota_e4_opcional`).
    #[test]
    fn texto_e4_ida_e_volta() {
        for (valor, texto) in [
            (125_000, "12,5"),
            (100_000, "10"),
            (1, "0,0001"),
            (499_000, "49,9"),
            (123_456, "12,3456"),
            (0, "0"),
            (1_000_000, "100"),
        ] {
            assert_eq!(texto_e4(valor), texto, "{valor}");
            if valor > 0 {
                assert_eq!(nfe_core::decimal_e4("x", texto, 4).unwrap(), valor, "{texto}");
            }
            assert_eq!(
                nfe_core::aliquota_e4_opcional("x", texto).unwrap(),
                u32::try_from(valor).ok().filter(|v| *v <= 1_000_000),
                "{texto}"
            );
        }
    }

    /// Produto gravado → formulário → produto: o mesmo `NovoProduto`, com todos os CSOSN, todos os
    /// CST do ICMS (com os percentuais que cada um pede) e todos os CST do IBS/CBS.
    #[tokio::test]
    async fn produto_ida_e_volta_com_toda_a_tributacao() {
        use nfe_core::{Csosn, CstIbsCbs, CstIcms, Exigencia, Origem};

        use crate::Banco;
        use crate::empresas::NovaEmpresa;
        use crate::produtos::NovoProduto;

        let banco = Banco::em_memoria().await.unwrap();
        let empresa = banco
            .cadastrar_empresa(&NovaEmpresa::de_formulario(pacote().empresas[0].emitente.clone()).unwrap())
            .await
            .unwrap();
        let mut formularios = Vec::new();
        for (i, cst_ibs) in CstIbsCbs::TODAS.iter().enumerate() {
            let base = FormularioProduto {
                codigo: format!("IBS{i}"),
                descricao: "Relé auxiliar".into(),
                ncm: "85364900".into(),
                unidade: "PÇ".into(),
                preco: "12,3456".into(),
                atividade_simples: Some("02".into()),
                origem: Some(Origem::TODAS[i + 1].codigo().into()),
                cfop_interno: Some("5405".into()),
                cfop_interestadual: Some("6108".into()),
                c_benef: Some("SP123456".into()),
                cst_ibs_cbs: Some(cst_ibs.codigo().into()),
                c_class_trib: Some(format!("{}001", cst_ibs.codigo())),
                reducao_aliquota_ibs_cbs: cst_ibs.exige_reducao().then(|| "60".into()),
                informacoes_adicionais: Some("Garantia de 90 dias".into()),
                ..Default::default()
            };
            formularios.push((Crt::SimplesNacional, base));
        }
        for csosn in Csosn::TODAS {
            let f = FormularioProduto {
                codigo: format!("CSOSN{}", csosn.codigo()),
                csosn: Some(csosn.codigo().into()),
                ..formularios[0].1.clone()
            };
            formularios.push((Crt::SimplesNacional, f));
        }
        let pct = |e: Exigencia, v: &str| (e != Exigencia::NaoUsa).then(|| v.to_owned());
        for cst in CstIcms::TODAS {
            let f = FormularioProduto {
                codigo: format!("CST{}", cst.codigo()),
                cst_icms: Some(cst.codigo().into()),
                aliquota_icms: pct(cst.aliquota(), "18"),
                reducao_base: pct(cst.reducao(), "33,33"),
                percentual_diferido: pct(cst.diferimento(), "66,6667"),
                ..formularios[0].1.clone()
            };
            formularios.push((Crt::RegimeNormal, f));
        }
        for (crt, f) in formularios {
            let novo = NovoProduto::de_formulario(f.clone(), crt).unwrap();
            let gravado = banco.cadastrar_produto(empresa.id, &novo).await.unwrap();
            let volta = NovoProduto::de_formulario(formulario_produto(&gravado, crt), crt).unwrap();
            assert_eq!(volta, novo, "{}", f.codigo);
        }
    }

    /// Emitente e destinatário gravados → formulário → os mesmos dados validados.
    #[tokio::test]
    async fn empresa_e_destinatario_ida_e_volta() {
        use crate::Banco;
        use crate::destinatarios::NovoDestinatario;
        use crate::empresas::NovaEmpresa;

        let banco = Banco::em_memoria().await.unwrap();
        let formulario = FormularioEmpresa {
            nome_fantasia: Some("Sigilo".into()),
            complemento: Some("Sala 2".into()),
            telefone: Some("(11) 3333-4444".into()),
            email: Some("fiscal@exemplo.com.br".into()),
            aliquota_ibs_simples: Some("0,1".into()),
            aliquota_cbs_simples: Some("0,9".into()),
            credito_icms_simples: Some("1,25".into()),
            dispensa_ibs_cbs_simples: true,
            ..pacote().empresas[0].emitente.clone()
        };
        let nova = NovaEmpresa::de_formulario(formulario).unwrap();
        let empresa = banco.cadastrar_empresa(&nova).await.unwrap();
        assert_eq!(NovaEmpresa::de_formulario(formulario_empresa(&empresa)).unwrap(), nova);

        let dest = NovoDestinatario::de_formulario(FormularioDestinatario {
            documento: "11.222.333/0001-81".into(),
            nome: "Cliente & Cia".into(),
            ind_ie_dest: 1,
            ie: Some("110.042.490.114".into()),
            email: Some("compras@cliente.com.br".into()),
            telefone: Some("11999998888".into()),
            logradouro: "Avenida Paulista".into(),
            numero: "1000".into(),
            complemento: Some("Andar 5".into()),
            bairro: "Bela Vista".into(),
            codigo_municipio: "3550308".into(),
            uf: "SP".into(),
            cep: "01310-100".into(),
        })
        .unwrap();
        let gravado = banco.cadastrar_destinatario(empresa.id, &dest).await.unwrap();
        assert_eq!(
            NovoDestinatario::de_formulario(formulario_destinatario(&gravado)).unwrap(),
            dest
        );
    }

    fn arquivo_com_cabecalho(cofre: &Cofre, cab: &CabecalhoCofre) -> Vec<u8> {
        montar(cofre, cab, &serde_json::to_vec(&pacote()).unwrap())
    }

    /// Monta o arquivo à mão com o cabeçalho e o conteúdo dados.
    fn montar(cofre: &Cofre, cab: &CabecalhoCofre, conteudo: &[u8]) -> Vec<u8> {
        let cab_json = serde_json::to_vec(cab).unwrap();
        let contexto = format!("{CONTEXTO}{}", String::from_utf8(cab_json.clone()).unwrap());
        let mut bytes = IDENTIFICADOR.to_vec();
        bytes.extend_from_slice(&VERSAO.to_be_bytes());
        bytes.extend_from_slice(&u32::try_from(cab_json.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(&cab_json);
        bytes.extend_from_slice(&cofre.cifrar(conteudo, &contexto).unwrap());
        let sha = Sha256::digest(&bytes);
        bytes.extend_from_slice(&sha);
        bytes
    }
}
