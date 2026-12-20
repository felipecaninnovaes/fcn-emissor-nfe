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

use crate::cofre::{CabecalhoCofre, Cofre, ErroCofre};
use crate::destinatarios::FormularioDestinatario;
use crate::empresas::{Ambiente, FormularioEmpresa};
use crate::produtos::FormularioProduto;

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
    #[error("senha da exportação incorreta")]
    SenhaIncorreta,
    #[error("senha da exportação muito curta (mínimo 10 caracteres)")]
    SenhaCurta,
    #[error("senha da exportação fácil de adivinhar (só números, sequência ou palavra comum); use uma frase")]
    SenhaFraca,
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

/// Cifra o pacote com a senha da exportação (Argon2id com os parâmetros do cofre). A derivação
/// roda fora do executor, como a abertura do cofre.
pub async fn gravar(pacote: &Pacote, senha: String) -> Result<Vec<u8>, ErroPacote> {
    // Assume o buffer da senha: zerado quando a derivação terminar.
    let senha = Zeroizing::new(senha);
    let (cofre, _) = tokio::task::spawn_blocking(move || Cofre::criar(&senha))
        .await
        .map_err(|e| ErroPacote::Interno(e.to_string()))?
        .map_err(erro_ao_criar)?;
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
        let bytes = gravar(&pacote(), SENHA.into()).await.unwrap();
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
        let e = gravar(&pacote(), "abc-12345".into()).await.unwrap_err();
        assert_eq!(e, ErroPacote::SenhaCurta);
        assert!(e.to_string().starts_with("senha da exportação"), "{e}");
    }

    /// CA4: a senha previsível é recusada como no cofre.
    #[tokio::test]
    async fn ca4_senha_previsivel() {
        for fraca in ["1234567890", "Senha@2026", "empresa2026"] {
            let e = gravar(&pacote(), fraca.into()).await.unwrap_err();
            assert_eq!(e, ErroPacote::SenhaFraca, "{fraca}");
            assert!(e.to_string().contains("senha da exportação"), "{e}");
            assert!(!e.to_string().contains("mestra"), "{e}");
        }
    }

    /// CA5: senha errada.
    #[tokio::test]
    async fn ca5_senha_errada() {
        let e = erro(arquivo(), "outra senha qualquer").await;
        assert_eq!(e.to_string(), "senha da exportação incorreta");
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
