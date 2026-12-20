//! Senha mestra: criar o cofre na primeira abertura, abrir, bloquear (spec 0002, R3 e R4).

use std::sync::Arc;

use serde::Serialize;
use zeroize::Zeroizing;

use nfe_db::{Banco, ErroBanco, ErroCofre};

use crate::{Estado, R, Sessao, texto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SituacaoCofre {
    pub existe: bool,
    pub aberto: bool,
}

pub async fn situacao(estado: &Estado) -> R<SituacaoCofre> {
    Ok(SituacaoCofre {
        existe: Banco::cofre_existe(estado.caminho_banco()).await.map_err(texto)?,
        aberto: estado.aberto(),
    })
}

/// Primeira abertura: cria `emissor-nfe.cofre` e `emissor-nfe.db` com a senha mestra.
pub async fn criar(estado: &Estado, senha: String) -> R<()> {
    let senha = Zeroizing::new(senha);
    let (banco, cofre) = Banco::criar_protegido(estado.caminho_banco(), senha.to_string())
        .await
        .map_err(texto)?;
    // Contagem que sobrou de um cofre antigo (apagado) não é deste cofre: não vai para a auditoria.
    match std::fs::remove_file(estado.caminho_senhas_erradas()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!(erro = %e, "não foi possível apagar a contagem antiga de senhas mestras erradas"),
    }
    iniciar(estado, banco, cofre).await
}

/// Abre o banco com a senha mestra. Senha errada não apaga nem recria nada; as tentativas erradas
/// vão para a auditoria na próxima abertura (o banco não abre sem a senha certa).
pub async fn abrir(estado: &Estado, senha: String) -> R<()> {
    let senha = Zeroizing::new(senha);
    match Banco::abrir_protegido(estado.caminho_banco(), senha.to_string()).await {
        Ok((banco, cofre)) => iniciar(estado, banco, cofre).await,
        Err(ErroBanco::Cofre(ErroCofre::SenhaIncorreta)) => {
            contar_senha_errada(estado);
            tracing::warn!("senha mestra incorreta");
            Err(ErroCofre::SenhaIncorreta.to_string())
        }
        Err(e) => Err(texto(e)),
    }
}

/// Tentativas erradas ainda não auditadas. Ficam num arquivo da pasta de dados, só com o número,
/// para chegar à auditoria mesmo se o app for fechado antes da senha certa (R11).
fn senhas_erradas(estado: &Estado) -> u32 {
    std::fs::read_to_string(estado.caminho_senhas_erradas())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn contar_senha_errada(estado: &Estado) {
    let n = senhas_erradas(estado).saturating_add(1);
    if let Err(e) = std::fs::write(estado.caminho_senhas_erradas(), n.to_string()) {
        tracing::warn!(erro = %e, "não foi possível guardar a contagem de senhas mestras erradas");
    }
}

async fn iniciar(estado: &Estado, banco: Banco, cofre: nfe_db::Cofre) -> R<()> {
    let erradas = senhas_erradas(estado);
    if erradas > 0 {
        banco
            .auditar(
                "senha_incorreta",
                None,
                Some(&format!("{erradas} tentativa(s) antes desta abertura")),
            )
            .await
            .map_err(texto)?;
        // Já na auditoria: a contagem recomeça. Se o arquivo não sair, a próxima abertura repete o
        // registro, o que é melhor que perdê-lo.
        if let Err(e) = std::fs::remove_file(estado.caminho_senhas_erradas()) {
            tracing::warn!(erro = %e, "não foi possível zerar a contagem de senhas mestras erradas");
        }
    }
    banco.auditar("cofre_aberto", None, None).await.map_err(texto)?;
    // O app fechou no meio de um envio: a nota fica incerta até o "Consultar na SEFAZ" (ADR 0009).
    let interrompidas = banco.marcar_envios_interrompidos().await.map_err(texto)?;
    if interrompidas > 0 {
        tracing::warn!(
            interrompidas,
            "notas em envio quando o app fechou ficaram em situação incerta"
        );
    }
    // O mesmo para o cancelamento: fica incerto até a consulta pela chave (spec 0005, R10; ADR 0010).
    let cancelamentos = banco.marcar_cancelamentos_interrompidos().await.map_err(texto)?;
    if cancelamentos > 0 {
        tracing::warn!(
            cancelamentos,
            "cancelamentos em envio quando o app fechou ficaram pendentes de confirmação"
        );
    }
    // E para a carta de correção (spec 0006, R10).
    let cartas = banco.marcar_cartas_correcao_interrompidas().await.map_err(texto)?;
    if cartas > 0 {
        tracing::warn!(
            cartas,
            "cartas de correção em envio quando o app fechou ficaram pendentes de confirmação"
        );
    }
    let anterior = estado.trocar_sessao(Some(Sessao {
        banco,
        cofre: Arc::new(cofre),
    }));
    if let Some(s) = anterior {
        s.banco.fechar().await;
    }
    tracing::info!("cofre aberto");
    Ok(())
}

/// Descarta a chave da memória e fecha o banco; os comandos de dados voltam a responder
/// "cofre bloqueado" até a senha ser informada de novo.
///
/// Com uma operação na SEFAZ em andamento (status, emissão, cancelamento, carta de correção ou
/// consulta da nota), recusa: fechar o
/// banco agora faria a operação perder o resultado e a auditoria (spec 0003, R13). Falha ao auditar
/// o bloqueio não impede o bloqueio (fica no log).
pub async fn bloquear(estado: &Estado) -> R<()> {
    if estado.operacao_em_andamento() {
        return Err(
            "aguarde a consulta de status, a emissão, o cancelamento, a carta de correção, a consulta da nota na SEFAZ ou a gravação na pasta das notas terminar para bloquear".into(),
        );
    }
    // O arquivo de empresas decifrado não sobrevive ao bloqueio (spec 0021).
    crate::servicos::transferencia::cancelar_importacao(estado);
    if let Some(sessao) = estado.trocar_sessao(None) {
        if let Err(e) = sessao.banco.auditar("cofre_bloqueado", None, None).await {
            tracing::warn!(erro = %e, "não foi possível auditar o bloqueio do cofre");
        }
        sessao.banco.fechar().await;
        tracing::info!("cofre bloqueado");
    }
    Ok(())
}
