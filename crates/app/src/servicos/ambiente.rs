//! Troca do ambiente do emitente (spec 0008, R3 a R5, R12): ativar a Produção, depois da
//! confirmação pelo CNPJ, das pré-condições e de um status 107 da SEFAZ-SP de Produção, e voltar
//! para Homologação. Toda recusa da ativação vai para a auditoria com o motivo, nunca com o CNPJ
//! digitado.

use chrono::{DateTime, Utc};
use serde::Serialize;

use nfe_cert::CertificadoA1;
use nfe_core::{Ambiente, Uf};
use nfe_db::Banco;
use nfe_db::empresas::Empresa;
use nfe_db::numeracao::Numeracao;
use nfe_sefaz::{Sefaz, Servico};
use nfe_xml::{ler_status, pedido_status};

use super::cancelamento::certificado_valido;
use super::status::tipo_da_falha;
use crate::estado::EmAndamento;
use crate::{Estado, R, Sessao, texto};

/// O que o diálogo "Ativar Produção" mostra (R3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparoAtivacao {
    pub razao_social: String,
    /// CNPJ com pontuação, para o usuário conferir o que vai digitar.
    pub cnpj: String,
    /// A numeração de Produção guardada (de uma ativação anterior) ou série 1, número 1 (CA8).
    pub numeracao: Numeracao,
    /// Envio sem resposta que impede a troca agora (R4), se houver.
    pub pendencia: Option<String>,
}

/// Dados do diálogo de ativação, sem gravar nada.
pub async fn preparar_ativacao(estado: &Estado, empresa_id: i64) -> R<PreparoAtivacao> {
    let banco = &estado.sessao()?.banco;
    let empresa = banco.empresa(empresa_id).await.map_err(texto)?;
    if empresa.ambiente == Ambiente::Producao {
        return Err("o emitente já está em Produção".into());
    }
    Ok(PreparoAtivacao {
        razao_social: empresa.razao_social,
        cnpj: empresa.cnpj.to_string(),
        numeracao: banco.numeracao(empresa_id, Ambiente::Producao).await.map_err(texto)?,
        pendencia: banco.envio_sem_resposta(empresa_id).await.map_err(texto)?,
    })
}

/// O CNPJ digitado confere com o cadastrado: só letras e números contam, sem diferenciar
/// maiúsculas de minúsculas (CNPJ alfanumérico).
pub(crate) fn cnpj_confere(digitado: &str, cadastrado: &str) -> bool {
    let normalizado: String = digitado
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    !normalizado.is_empty() && normalizado == cadastrado
}

/// Registra a recusa na auditoria e no log e devolve a mensagem para o usuário.
async fn recusar(banco: &Banco, empresa_id: i64, motivo: &str, mensagem: String) -> String {
    if let Err(e) = banco.auditar_recusa_producao(empresa_id, motivo).await {
        return texto(e);
    }
    tracing::warn!(
        empresa_id,
        ambiente = "producao",
        motivo,
        "ativação da Produção recusada"
    );
    mensagem
}

/// O que passa pelas pré-condições da Produção (R4): a ativação e a conferência da numeração de
/// uma empresa importada em Produção (spec 0021, R8). Só muda o texto das mensagens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operacao {
    Ativacao,
    Conferencia,
}

impl Operacao {
    fn antes_de(self) -> &'static str {
        match self {
            Self::Ativacao => "ativar a Produção",
            Self::Conferencia => "conferir a numeração em Produção",
        }
    }

    fn consequencia(self) -> &'static str {
        match self {
            Self::Ativacao => "a Produção não foi ativada",
            Self::Conferencia => "a numeração não foi conferida",
        }
    }
}

/// Por que as pré-condições da Produção não passaram.
pub(crate) enum Falha {
    /// Recusa que vai para a auditoria (`motivo`) e para o usuário (`mensagem`).
    Recusa { motivo: String, mensagem: String },
    /// Erro do banco, sem auditoria.
    Erro(String),
}

fn recusa(motivo: impl Into<String>, mensagem: impl Into<String>) -> Falha {
    Falha::Recusa {
        motivo: motivo.into(),
        mensagem: mensagem.into(),
    }
}

/// Pré-condições da Produção (R4), na ordem: responsável técnico, certificado ativo na validade e
/// status 107 da SEFAZ-SP de Produção, consultado agora. Devolve o `cStat`. A confirmação pelo CNPJ
/// fica com quem chama, antes.
pub(crate) async fn exigir_producao<S, F>(
    sessao: &Sessao,
    empresa_id: i64,
    agora: DateTime<Utc>,
    cliente: F,
    operacao: Operacao,
) -> Result<u16, Falha>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
{
    let banco = &sessao.banco;
    if banco
        .responsavel_tecnico()
        .await
        .map_err(|e| Falha::Erro(texto(e)))?
        .is_none()
    {
        return Err(recusa(
            "responsável técnico não cadastrado",
            format!("configure o responsável técnico antes de {}", operacao.antes_de()),
        ));
    }
    let certificado = certificado_valido(sessao, empresa_id, agora)
        .await
        .map_err(|e| recusa(e.clone(), e))?;
    let sefaz =
        cliente(&certificado, Ambiente::Producao).map_err(|e| recusa("cliente da SEFAZ de Produção não montado", e))?;
    let pedido = pedido_status(Ambiente::Producao, Uf::Sp);
    let resposta = sefaz.enviar(Servico::StatusServico, &pedido).await.map_err(|e| {
        recusa(
            format!("status da SEFAZ de Produção: falha: {}", tipo_da_falha(&e)),
            format!(
                "a SEFAZ de Produção não respondeu ao status ({e}); {}",
                operacao.consequencia()
            ),
        )
    })?;
    let retorno = ler_status(&resposta).map_err(|e| {
        recusa(
            "status da SEFAZ de Produção: falha: resposta ilegível",
            format!(
                "resposta da SEFAZ de Produção ilegível ({e}); {}",
                operacao.consequencia()
            ),
        )
    })?;
    let c_stat = retorno.situacao.c_stat;
    if c_stat != 107 {
        return Err(recusa(
            format!(
                "status da SEFAZ de Produção: cStat {c_stat} ({})",
                retorno.situacao.x_motivo
            ),
            format!(
                "a SEFAZ de Produção respondeu cStat {c_stat}: {}; {}",
                retorno.situacao.x_motivo,
                operacao.consequencia()
            ),
        ));
    }
    Ok(c_stat)
}

/// Ativa a Produção com a numeração dada (R3, R4). `cnpj_digitado` é a confirmação do diálogo e
/// `cliente` monta o acesso à SEFAZ do ambiente pedido (nos testes, uma simulada).
pub async fn ativar_producao<S, F>(
    estado: &Estado,
    empresa_id: i64,
    cnpj_digitado: &str,
    numeracao: Numeracao,
    cliente: F,
) -> R<Empresa>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
{
    ativar_producao_em(estado, empresa_id, cnpj_digitado, numeracao, Utc::now(), cliente).await
}

/// Como [`ativar_producao`], com a data que decide se o certificado está vencido.
pub async fn ativar_producao_em<S, F>(
    estado: &Estado,
    empresa_id: i64,
    cnpj_digitado: &str,
    numeracao: Numeracao,
    agora: DateTime<Utc>,
    cliente: F,
) -> R<Empresa>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
{
    let sessao = estado.sessao()?;
    // Antes do primeiro `await`: nenhuma emissão, consulta ou evento corre durante a troca.
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    let empresa = banco.empresa(empresa_id).await.map_err(texto)?;
    if empresa.ambiente == Ambiente::Producao {
        return Err("o emitente já está em Produção".into());
    }
    if !cnpj_confere(cnpj_digitado, empresa.cnpj.as_str()) {
        return Err(recusar(
            banco,
            empresa_id,
            "CNPJ de confirmação não confere",
            "o CNPJ digitado não confere com o do emitente; a Produção não foi ativada".into(),
        )
        .await);
    }
    if let Err(e) = banco
        .conferir_nova_numeracao(empresa_id, Ambiente::Producao, numeracao)
        .await
    {
        let motivo = format!("numeração de Produção recusada: {e}");
        return Err(recusar(banco, empresa_id, &motivo, motivo.clone()).await);
    }
    if let Some(pendencia) = banco.envio_sem_resposta(empresa_id).await.map_err(texto)? {
        return Err(recusar(banco, empresa_id, &pendencia, pendencia.clone()).await);
    }
    let c_stat = match exigir_producao(&sessao, empresa_id, agora, cliente, Operacao::Ativacao).await {
        Ok(c) => c,
        Err(Falha::Erro(e)) => return Err(e),
        Err(Falha::Recusa { motivo, mensagem }) => return Err(recusar(banco, empresa_id, &motivo, mensagem).await),
    };
    if let Err(e) = banco.ativar_producao(empresa_id, numeracao, c_stat).await {
        let motivo = texto(e);
        return Err(recusar(banco, empresa_id, &motivo, motivo.clone()).await);
    }
    tracing::info!(
        empresa_id,
        ambiente = "producao",
        serie = numeracao.serie,
        proximo_numero = numeracao.proximo_numero,
        c_stat,
        "Produção ativada"
    );
    banco.empresa(empresa_id).await.map_err(texto)
}

/// Volta o emitente para Homologação (R5): só a confirmação simples do diálogo e nenhum envio sem
/// resposta. A numeração de cada ambiente fica como está.
pub async fn voltar_homologacao(estado: &Estado, empresa_id: i64) -> R<Empresa> {
    let sessao = estado.sessao()?;
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    banco.voltar_homologacao(empresa_id).await.map_err(texto)?;
    tracing::info!(empresa_id, ambiente = "homologacao", "volta para Homologação");
    banco.empresa(empresa_id).await.map_err(texto)
}

#[cfg(test)]
mod testes {
    use super::cnpj_confere;

    #[test]
    fn cnpj_com_ou_sem_pontuacao_e_em_minusculas() {
        assert!(cnpj_confere("11.222.333/0001-81", "11222333000181"));
        assert!(cnpj_confere(" 11222333000181 ", "11222333000181"));
        assert!(cnpj_confere("12.abc.345/01de-35", "12ABC34501DE35"));
        assert!(!cnpj_confere("11.222.333/0001-82", "11222333000181"));
        assert!(!cnpj_confere("", "11222333000181"));
        assert!(!cnpj_confere("./-", "11222333000181"));
    }
}
