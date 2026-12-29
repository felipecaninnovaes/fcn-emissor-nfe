//! Certificado A1 pela interface (spec 0002, R7 e R8). O caminho do `.pfx` vem do diálogo do
//! sistema, no lado Rust, e fica guardado no [`Estado`]; a interface só recebe e devolve o índice.
//! Assim nenhum caminho vindo da interface é aberto.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::{Estado, R, texto};

/// Teto do `.pfx` lido do disco: um A1 tem poucos KB; um arquivo errado de centenas de MB não é
/// carregado inteiro na memória.
const TAMANHO_MAXIMO_PFX: u64 = 1024 * 1024;

/// O que a interface vê do arquivo escolhido: o índice e o nome, nunca o caminho.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArquivoEscolhido {
    pub id: usize,
    pub nome: String,
}

/// Resumo do certificado importado, para o aviso de sucesso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CertificadoImportado {
    pub titular: String,
    pub valido_ate: DateTime<Utc>,
}

/// Guarda o caminho escolhido no diálogo do sistema (só o lado Rust chama).
pub fn registrar_arquivo(estado: &Estado, caminho: PathBuf) -> ArquivoEscolhido {
    let nome = caminho
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut lista = estado.arquivos_escolhidos.lock().unwrap_or_else(|e| e.into_inner());
    lista.push(caminho);
    ArquivoEscolhido {
        id: lista.len() - 1,
        nome,
    }
}

/// O caminho guardado por [`registrar_arquivo`] com este índice.
pub(crate) fn caminho_escolhido(estado: &Estado, id: usize) -> Option<PathBuf> {
    estado.arquivos_escolhidos.lock().ok().and_then(|l| l.get(id).cloned())
}

fn arquivo_escolhido(estado: &Estado, id: usize) -> R<PathBuf> {
    caminho_escolhido(estado, id).ok_or_else(|| "escolha o arquivo do certificado de novo".to_string())
}

pub async fn importar(estado: &Estado, empresa_id: i64, arquivo: usize, senha: String) -> R<CertificadoImportado> {
    importar_em(estado, empresa_id, arquivo, senha, Utc::now()).await
}

pub async fn importar_em(
    estado: &Estado,
    empresa_id: i64,
    arquivo: usize,
    senha: String,
    agora: DateTime<Utc>,
) -> R<CertificadoImportado> {
    let sessao = estado.sessao()?;
    let senha = Zeroizing::new(senha);
    let caminho = arquivo_escolhido(estado, arquivo)?;
    let ler = |e: std::io::Error| format!("não foi possível ler o arquivo do certificado: {e}");
    if std::fs::metadata(&caminho).map_err(ler)?.len() > TAMANHO_MAXIMO_PFX {
        return Err("arquivo grande demais para ser um certificado A1 (.pfx tem poucos KB)".into());
    }
    let pfx = Zeroizing::new(std::fs::read(&caminho).map_err(ler)?);
    let info = sessao
        .banco
        .importar_certificado(&sessao.cofre, empresa_id, &pfx, &senha, agora)
        .await
        .map_err(texto)?;
    tracing::info!(empresa_id, thumbprint = %info.thumbprint, "certificado importado");
    Ok(CertificadoImportado {
        titular: info.titular,
        valido_ate: info.valido_ate,
    })
}

pub async fn ativar(estado: &Estado, empresa_id: i64, certificado_id: i64) -> R<()> {
    estado
        .sessao()?
        .banco
        .ativar_certificado(empresa_id, certificado_id, Utc::now())
        .await
        .map_err(texto)
}
