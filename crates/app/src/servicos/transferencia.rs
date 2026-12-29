//! Exportar e importar empresas entre máquinas (spec 0021; ADR 0015). O arquivo `.nfeemp` vai
//! cifrado com a senha da exportação, nunca com a senha mestra. Os caminhos vêm do seletor do
//! sistema, no lado Rust: a interface só conhece o índice do arquivo escolhido. A senha não vai para
//! o [`Estado`], para o log nem para a auditoria (R3, R11).

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use zeroize::Zeroizing;

use nfe_cert::CertificadoA1;
use nfe_core::Ambiente;
use nfe_db::empresas::Empresa;
use nfe_db::numeracao::Numeracao;
use nfe_sefaz::Sefaz;

use nfe_db::pacote::{self, EXTENSAO, Pacote};
use nfe_db::transferencia::{Importada, ItemPrevia};

use crate::estado::{EmAndamento, GravacaoEmAndamento};
use crate::servicos::ambiente::{Falha, Operacao, cnpj_confere, exigir_producao};
use crate::servicos::certificados::caminho_escolhido;
use crate::{Estado, R, texto};

/// Campos dos erros do diálogo de exportação (a interface põe a mensagem junto deles).
pub mod campos {
    pub const EMPRESAS: &str = "empresas";
    pub const CONFIRMACAO: &str = "confirmação da senha";
}

/// Nome sugerido no seletor (R1): `empresas-AAAA-MM-DD.nfeemp`.
pub fn nome_sugerido(hoje: chrono::NaiveDate) -> String {
    format!("empresas-{}.{EXTENSAO}", hoje.format("%Y-%m-%d"))
}

/// O caminho escolhido, com a extensão `.nfeemp` se o operador a apagou.
fn com_extensao(caminho: PathBuf) -> PathBuf {
    if caminho.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSAO)) {
        return caminho;
    }
    let mut nome = caminho.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    nome.push(format!(".{EXTENSAO}"));
    caminho.with_file_name(nome)
}

/// Grava pelo temporário e renomeia: um corte de energia nunca deixa o arquivo pela metade.
fn gravar_arquivo(destino: &Path, bytes: &[u8]) -> R<()> {
    let mut nome = destino.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    nome.push(".tmp");
    let temporario = destino.with_file_name(nome);
    let erro = |e: std::io::Error| format!("não foi possível gravar o arquivo da exportação: {e}");
    {
        let mut f = std::fs::File::create(&temporario).map_err(erro)?;
        f.write_all(bytes).map_err(erro)?;
        f.sync_all().map_err(erro)?;
    }
    std::fs::rename(&temporario, destino).map_err(|e| {
        let _ = std::fs::remove_file(&temporario);
        erro(e)
    })
}

/// "Exportar…" (R1 a R3). Confere o cofre, a marcação e a confirmação, monta o pacote e cifra antes
/// de abrir o seletor: senha fraca ou empresa desativada recusam sem perguntar onde salvar.
/// `destino` recebe o nome sugerido e devolve o caminho escolhido, ou `None` se o operador
/// cancelou (então nada é gravado e o resultado é `false`).
pub async fn exportar<D>(estado: &Estado, ids: &[i64], senha: String, confirmacao: String, destino: D) -> R<bool>
where
    D: FnOnce(&str) -> Option<PathBuf>,
{
    let senha = Zeroizing::new(senha);
    let confirmacao = Zeroizing::new(confirmacao);
    let sessao = estado.sessao()?;
    if ids.is_empty() {
        return Err(format!("{}: marque pelo menos uma empresa", campos::EMPRESAS));
    }
    if *senha != *confirmacao {
        return Err(format!("{}: não é igual à senha", campos::CONFIRMACAO));
    }
    let banco = &sessao.banco;
    let pacote = banco.pacote_de(ids).await.map_err(texto)?;
    let bytes = pacote::gravar(&pacote, senha.to_string(), sessao.cofre.cabecalho())
        .await
        .map_err(texto)?;
    let Some(caminho) = destino(&nome_sugerido(chrono::Local::now().date_naive())) else {
        return Ok(false);
    };
    gravar_arquivo(&com_extensao(caminho), &bytes)?;
    let cnpjs: Vec<String> = pacote.empresas.iter().map(|e| e.emitente.cnpj.clone()).collect();
    banco
        .auditar("empresas_exportadas", None, Some(&cnpjs.join(", ")))
        .await
        .map_err(texto)?;
    tracing::info!(
        empresas = pacote.empresas.len(),
        produtos = pacote.empresas.iter().map(|e| e.produtos.len()).sum::<usize>(),
        destinatarios = pacote.empresas.iter().map(|e| e.destinatarios.len()).sum::<usize>(),
        "empresas exportadas"
    );
    Ok(true)
}

/// "Abrir" (R4, R5): lê o arquivo escolhido (até 50 MB, conferido antes de ler), decifra com a
/// senha da exportação e devolve a prévia. O pacote decifrado fica no [`Estado`] até importar,
/// cancelar ou bloquear o cofre; nada é gravado no banco.
pub async fn abrir(estado: &Estado, arquivo: usize, senha: String) -> R<Vec<ItemPrevia>> {
    let senha = Zeroizing::new(senha);
    let sessao = estado.sessao()?;
    let caminho = caminho_escolhido(estado, arquivo).ok_or("escolha o arquivo da exportação de novo")?;
    let ler = |e: std::io::Error| format!("não foi possível ler o arquivo: {e}");
    pacote::conferir_tamanho(std::fs::metadata(&caminho).map_err(ler)?.len()).map_err(texto)?;
    let bytes = std::fs::read(&caminho).map_err(ler)?;
    let pacote = pacote::ler(bytes, senha.to_string()).await.map_err(texto)?;
    let previa = sessao.banco.previa_importacao(&pacote).await.map_err(texto)?;
    *estado.pacote_aberto.lock().unwrap_or_else(|e| e.into_inner()) = Some(pacote);
    tracing::info!(empresas = previa.len(), "arquivo de empresas aberto");
    Ok(previa)
}

/// "Cancelar" da prévia: descarta o pacote decifrado.
pub fn cancelar_importacao(estado: &Estado) {
    estado.pacote_aberto.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn pacote_aberto(estado: &Estado) -> R<Pacote> {
    estado
        .pacote_aberto
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| "abra o arquivo da exportação de novo".to_string())
}

/// "Importar" (R6, R9, R10): as empresas marcadas na prévia, tudo ou nada. As que já existem ficam
/// ocupadas durante a gravação, como numa emissão; uma ocupada recusa a importação inteira.
pub async fn importar(estado: &Estado, cnpjs: &[String]) -> R<Vec<Importada>> {
    let sessao = estado.sessao()?;
    let pacote = pacote_aberto(estado)?;
    let banco = &sessao.banco;
    let marcados: HashSet<String> = cnpjs
        .iter()
        .filter_map(|c| nfe_core::Cnpj::parse(c).ok())
        .map(|c| c.as_str().to_owned())
        .collect();
    // Antes de gravar: nenhuma emissão, consulta ou evento corre na empresa que vai mudar.
    let mut ocupadas = Vec::new();
    for e in banco.empresas(true).await.map_err(texto)? {
        if marcados.contains(e.cnpj.as_str()) {
            ocupadas.push(EmAndamento::marcar(estado, e.id)?);
        }
    }
    let _gravando = GravacaoEmAndamento::marcar(estado);
    let importadas = banco.importar_empresas(&pacote, cnpjs).await.map_err(texto)?;
    drop(ocupadas);
    cancelar_importacao(estado);
    tracing::info!(
        criadas = importadas.iter().filter(|i| i.criada).count(),
        atualizadas = importadas.iter().filter(|i| !i.criada).count(),
        produtos = importadas.iter().map(|i| i.produtos).sum::<usize>(),
        destinatarios = importadas.iter().map(|i| i.destinatarios).sum::<usize>(),
        "empresas importadas"
    );
    Ok(importadas)
}

/// Registra a recusa da conferência na auditoria e no log e devolve a mensagem. O motivo nunca leva
/// o CNPJ digitado.
async fn recusar_conferencia(banco: &nfe_db::Banco, empresa_id: i64, motivo: &str, mensagem: String) -> String {
    if let Err(e) = banco
        .auditar("conferencia_recusada", Some(empresa_id), Some(motivo))
        .await
    {
        return texto(e);
    }
    tracing::warn!(
        empresa_id,
        ambiente = "producao",
        motivo,
        "conferência da numeração recusada"
    );
    mensagem
}

/// "Conferir numeração" (R7, R8): grava a série e o próximo número do ambiente atual e tira a marca.
/// Em Produção, passa antes pela confirmação do CNPJ e pelas pré-condições da ativação, com o status
/// 107 consultado agora; uma recusa deixa a marca e vai para a auditoria.
pub async fn conferir_numeracao<S, F>(
    estado: &Estado,
    empresa_id: i64,
    numeracao: Numeracao,
    cnpj_digitado: &str,
    cliente: F,
) -> R<Empresa>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
{
    conferir_numeracao_em(estado, empresa_id, numeracao, cnpj_digitado, Utc::now(), cliente).await
}

/// Como [`conferir_numeracao`], com a data que decide se o certificado está vencido.
pub async fn conferir_numeracao_em<S, F>(
    estado: &Estado,
    empresa_id: i64,
    numeracao: Numeracao,
    cnpj_digitado: &str,
    agora: DateTime<Utc>,
    cliente: F,
) -> R<Empresa>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
{
    let sessao = estado.sessao()?;
    // Como a ativação: nenhuma emissão, consulta ou evento corre durante a conferência.
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    let empresa = banco.empresa(empresa_id).await.map_err(texto)?;
    if !empresa.conferir_numeracao {
        return Err("a numeração deste emitente já foi conferida".into());
    }
    let c_stat = match empresa.ambiente {
        Ambiente::Homologacao => None,
        Ambiente::Producao => {
            if !cnpj_confere(cnpj_digitado, empresa.cnpj.as_str()) {
                return Err(recusar_conferencia(
                    banco,
                    empresa_id,
                    "CNPJ de confirmação não confere",
                    "o CNPJ digitado não confere com o do emitente; a numeração não foi conferida".into(),
                )
                .await);
            }
            // A numeração errada recusa antes de falar com a SEFAZ.
            if let Err(e) = banco
                .conferir_nova_numeracao(empresa_id, Ambiente::Producao, numeracao)
                .await
            {
                let motivo = format!("numeração recusada: {e}");
                return Err(recusar_conferencia(banco, empresa_id, &motivo, texto(e)).await);
            }
            match exigir_producao(&sessao, empresa_id, agora, cliente, Operacao::Conferencia).await {
                Ok(c) => Some(c),
                Err(Falha::Erro(e)) => return Err(e),
                Err(Falha::Recusa { motivo, mensagem }) => {
                    return Err(recusar_conferencia(banco, empresa_id, &motivo, mensagem).await);
                }
            }
        }
    };
    let empresa = banco
        .conferir_numeracao_importada(empresa_id, numeracao, c_stat)
        .await
        .map_err(texto)?;
    tracing::info!(
        empresa_id,
        ambiente = empresa.ambiente.texto(),
        serie = numeracao.serie,
        proximo_numero = numeracao.proximo_numero,
        "numeração conferida"
    );
    Ok(empresa)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nome_sugerido_com_a_data() {
        let dia = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        assert_eq!(nome_sugerido(dia), "empresas-2026-12-19.nfeemp");
    }

    #[test]
    fn extensao_acrescentada_quando_falta() {
        assert_eq!(com_extensao("a/emp.nfeemp".into()), PathBuf::from("a/emp.nfeemp"));
        assert_eq!(com_extensao("a/emp.NFEEMP".into()), PathBuf::from("a/emp.NFEEMP"));
        assert_eq!(com_extensao("a/emp".into()), PathBuf::from("a/emp.nfeemp"));
        assert_eq!(com_extensao("a/emp.bak".into()), PathBuf::from("a/emp.bak.nfeemp"));
    }
}
