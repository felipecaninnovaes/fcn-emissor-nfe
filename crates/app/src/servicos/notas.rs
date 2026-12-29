//! Emissão e notas no app (spec 0003, R1, R5 a R11, R13 e R14; ADR 0009).
//!
//! A ordem da emissão é a da ADR 0009: trava do emitente, montagem, assinatura e XSD, cliente da
//! SEFAZ; só então a reserva do número, que grava a NF-e assinada na mesma transação; depois o envio
//! e o desfecho. O app nunca reenvia sozinho: a nota incerta espera o "Consultar na SEFAZ".

use chrono::{DateTime, FixedOffset, Local, Utc};
use serde::Serialize;

use nfe_cert::CertificadoA1;
use nfe_core::{ChaveAcesso, NumeroNf, gerar_cnf};
use nfe_db::busca::Mes;
use nfe_db::cancelamentos::{Cancelamento, SituacaoCancelamento};
use nfe_db::cartas_correcao::{CartaCorrecao, MAXIMO_CARTAS, SituacaoCartaCorrecao};
use nfe_db::empresas::Ambiente;
use nfe_db::notas::{DadosTentativa, Desfecho, Nota, Situacao, Tentativa, TipoXml};
use nfe_db::numeracao::Numeracao;
use nfe_db::{Banco, ErroBanco};
use nfe_sefaz::{Sefaz, Servico};
use nfe_xml::{Esquema, ValidadorXsd};

use crate::emissao::barreira;
use crate::emissao::desfecho::{self, AposEnvio};
use crate::emissao::montagem::{self, Esperado, FormularioEmissao, Montada, Revisao};
use crate::estado::{EmAndamento, GravacaoEmAndamento};
use crate::servicos::arquivamento::{self, ComAviso};
use crate::{Estado, R, Sessao, texto};

/// Se o emitente pode emitir agora e, se não, por quê (R1, R10; casos de borda do certificado).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disponibilidade {
    pub disponivel: bool,
    pub motivos: Vec<String>,
    pub numeracao: Numeracao,
}

const SEM_RESPONSAVEL: &str = "configure o responsável técnico (CNPJ, contato, e-mail e telefone) antes de emitir";

async fn motivos_de_bloqueio(banco: &Banco, sessao: &Sessao, empresa_id: i64, agora: DateTime<Utc>) -> R<Vec<String>> {
    let mut motivos = Vec::new();
    if banco.responsavel_tecnico().await.map_err(texto)?.is_none() {
        motivos.push(SEM_RESPONSAVEL.to_owned());
    }
    let empresa = banco.empresa(empresa_id).await.map_err(texto)?;
    if !empresa.ativa {
        motivos.push("o emitente está desativado; reative-o para emitir".into());
    }
    if empresa.conferir_numeracao {
        motivos.push(nfe_db::transferencia::MENSAGEM_CONFERIR_NUMERACAO.to_owned());
    }
    match banco.certificado_ativo(&sessao.cofre, empresa_id).await {
        Ok(c) if c.info().vencido_em(agora) => motivos.push(
            "o certificado ativo está vencido ou fora da validade; importe o certificado novo do emitente".into(),
        ),
        Ok(_) => {}
        Err(ErroBanco::NaoEncontrado(_)) => {
            motivos.push("sem certificado ativo: importe o certificado A1 do emitente".into())
        }
        Err(e) => return Err(texto(e)),
    }
    if let Some(n) = banco.nota_pendente(empresa_id).await.map_err(texto)? {
        motivos.push(format!(
            "a nota série {} número {} está em situação incerta: use \"Consultar na SEFAZ\" antes de emitir outra",
            n.serie, n.numero
        ));
    }
    Ok(motivos)
}

pub async fn disponibilidade(estado: &Estado, empresa_id: i64) -> R<Disponibilidade> {
    disponibilidade_em(estado, empresa_id, Utc::now()).await
}

pub async fn disponibilidade_em(estado: &Estado, empresa_id: i64, agora: DateTime<Utc>) -> R<Disponibilidade> {
    let sessao = estado.sessao()?;
    let banco = &sessao.banco;
    let mut motivos = motivos_de_bloqueio(banco, &sessao, empresa_id, agora).await?;
    let ambiente = banco.empresa(empresa_id).await.map_err(texto)?.ambiente;
    if let Err(m) = barreira::exigir_regras_vigentes(ambiente, dh_emi(agora)) {
        motivos.push(m);
    }
    Ok(Disponibilidade {
        disponivel: motivos.is_empty(),
        motivos,
        numeracao: banco.numeracao(empresa_id, ambiente).await.map_err(texto)?,
    })
}

/// Monta a nota com o que está no banco agora, sem gravar nada.
#[allow(clippy::too_many_arguments)]
async fn montar(
    banco: &Banco,
    empresa_id: i64,
    formulario: &FormularioEmissao,
    ambiente: Ambiente,
    serie: u16,
    numero: u32,
    cnf: nfe_core::CodigoNumerico,
    emissao: DateTime<FixedOffset>,
) -> R<Montada> {
    let empresa = banco.empresa(empresa_id).await.map_err(texto)?;
    let destinatario = banco.destinatario(formulario.destinatario_id).await.map_err(texto)?;
    // Cada linha com o cadastro atual do produto (spec 0004, R5). Linha cujo produto não existe vira
    // a mensagem da linha, como a de produto desativado ou de outro emitente.
    let mut produtos = Vec::with_capacity(formulario.itens.len().min(nfe_xml::MAX_ITENS));
    for (i, linha) in formulario.itens.iter().take(nfe_xml::MAX_ITENS).enumerate() {
        match banco.produto(linha.produto_id).await {
            Ok(p) => produtos.push(p),
            Err(ErroBanco::NaoEncontrado(_)) => {
                return Err(format!(
                    "linha {}: o produto não existe mais; troque o produto ou remova a linha",
                    i + 1
                ));
            }
            Err(e) => return Err(texto(e)),
        }
    }
    let responsavel = banco
        .responsavel_tecnico()
        .await
        .map_err(texto)?
        .ok_or(SEM_RESPONSAVEL)?;
    montagem::montar(
        &empresa,
        &destinatario,
        &produtos,
        &responsavel,
        formulario,
        ambiente,
        serie,
        numero,
        cnf,
        emissao,
    )
}

/// `dhEmi` de `agora`: no fuso da máquina e sem frações de segundo.
fn dh_emi(agora: DateTime<Utc>) -> DateTime<FixedOffset> {
    let local = agora.with_timezone(&Local).fixed_offset();
    local - chrono::Duration::nanoseconds(i64::from(local.timestamp_subsec_nanos()))
}

/// Revisão antes do envio (R5, R6): confere tudo e mostra série e número que serão usados, sem
/// gravar nada nem reservar número.
pub async fn preparar(estado: &Estado, empresa_id: i64, formulario: FormularioEmissao) -> R<Revisao> {
    preparar_em(estado, empresa_id, formulario, Utc::now()).await
}

/// Como [`preparar`], com o relógio injetado (validade do certificado, regras do IBS/CBS e barreira de 2029).
pub async fn preparar_em(
    estado: &Estado,
    empresa_id: i64,
    formulario: FormularioEmissao,
    agora: DateTime<Utc>,
) -> R<Revisao> {
    let sessao = estado.sessao()?;
    let banco = &sessao.banco;
    let motivos = motivos_de_bloqueio(banco, &sessao, empresa_id, agora).await?;
    if !motivos.is_empty() {
        return Err(motivos.join("; "));
    }
    let ambiente = banco.empresa(empresa_id).await.map_err(texto)?.ambiente;
    let emissao = dh_emi(agora);
    barreira::exigir_regras_vigentes(ambiente, emissao)?;
    let n = banco.numeracao(empresa_id, ambiente).await.map_err(texto)?;
    let cnf = gerar_cnf(NumeroNf::new(u64::from(n.proximo_numero)).map_err(texto)?);
    Ok(montar(
        banco,
        empresa_id,
        &formulario,
        ambiente,
        n.serie,
        n.proximo_numero,
        cnf,
        emissao,
    )
    .await?
    .revisao)
}

/// NF-e pronta para enviar: assinada, validada no XSD e com o lote montado.
struct Assinada {
    montada: Montada,
    chave: ChaveAcesso,
    nfe: String,
    lote: String,
}

fn assinar(montada: Montada, certificado: &CertificadoA1, validador: &impl ValidadorXsd) -> R<Assinada> {
    let gerada = nfe_xml::gerar_nfe(&montada.dados).map_err(|e| format!("NF-e inválida: {e}"))?;
    let nfe = gerada.assinar(certificado).map_err(texto)?;
    let id_lote = u64::try_from(montada.dados.emissao.timestamp()).unwrap_or(1);
    let lote = nfe_xml::lote_nfe(&nfe, id_lote);
    validador
        .validar(&lote, Esquema::EnviNFe)
        .map_err(|e| format!("NF-e recusada antes do envio, nada foi gravado: {e}"))?;
    Ok(Assinada {
        montada,
        chave: gerada.chave,
        nfe,
        lote,
    })
}

/// O certificado ativo, já conferido pela disponibilidade.
async fn certificado(sessao: &Sessao, empresa_id: i64) -> R<CertificadoA1> {
    sessao
        .banco
        .certificado_ativo(&sessao.cofre, empresa_id)
        .await
        .map_err(texto)
}

/// Envia a tentativa já gravada e registra o desfecho (uma consulta de recibo no máximo).
async fn enviar_e_registrar<S: Sefaz>(
    banco: &Banco,
    sefaz: &S,
    validador: &impl ValidadorXsd,
    nota_id: i64,
    tentativa_id: i64,
    assinada: &Assinada,
) -> R<Nota> {
    let chave = assinada.chave.as_str();
    let mut retornos: Vec<(TipoXml, String)> = Vec::new();
    let retorno = sefaz.enviar(Servico::Autorizacao, &assinada.lote).await;
    if let Ok(xml) = &retorno {
        retornos.push((TipoXml::AutorizacaoRet, xml.clone()));
    }
    let desfecho = match desfecho::apos_envio(chave, &assinada.nfe, &retorno) {
        AposEnvio::Desfecho(d) => d,
        AposEnvio::ConsultarRecibo(recibo) => {
            let pedido = nfe_xml::pedido_consulta_recibo(assinada.montada.dados.ambiente, &recibo)
                .map_err(texto)
                .and_then(|p| validador.validar(&p, Esquema::ConsReciNFe).map(|()| p).map_err(texto));
            match pedido {
                Ok(pedido) => {
                    let retorno = sefaz.enviar(Servico::RetAutorizacao, &pedido).await;
                    if let Ok(xml) = &retorno {
                        retornos.push((TipoXml::ReciboRet, xml.clone()));
                    }
                    desfecho::apos_recibo(chave, &assinada.nfe, &retorno)
                }
                Err(e) => Desfecho::Incerta {
                    c_stat: Some(103),
                    x_motivo: format!(
                        "recibo recebido, mas a consulta não pôde ser montada ({e}); use \"Consultar na SEFAZ\""
                    ),
                    falha: None,
                },
            }
        }
    };
    let retornos: Vec<(TipoXml, &str)> = retornos.iter().map(|(t, x)| (*t, x.as_str())).collect();
    let nota = banco
        .registrar_desfecho(nota_id, tentativa_id, &retornos, &desfecho, "nfe_enviada")
        .await
        .map_err(texto)?;
    tracing::info!(
        nota_id,
        ambiente = nota.ambiente.texto(),
        situacao = nota.situacao.texto(),
        c_stat = nota.c_stat,
        "NF-e enviada"
    );
    Ok(nota)
}

fn dados_tentativa<'a>(assinada: &'a Assinada, formulario: &'a str, emitida_em: &'a str) -> DadosTentativa<'a> {
    DadosTentativa {
        chave: assinada.chave.as_str(),
        nfe_assinada: &assinada.nfe,
        destinatario_nome: &assinada.montada.revisao.destinatario,
        valor_total_centavos: assinada.montada.revisao.valor_total_centavos,
        emitida_em,
        formulario,
    }
}

/// Confirma a emissão revisada (R7, R8). `esperado` é o que a revisão mostrou: se o ambiente do
/// emitente, a série ou o número mudaram desde então, nada é gravado (spec 0008). `cliente` monta o acesso à SEFAZ (nos testes, uma simulada) e
/// `validador` confere o XSD.
pub async fn confirmar<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    formulario: FormularioEmissao,
    esperado: Esperado,
    validador: &V,
    cliente: F,
) -> R<ComAviso<Nota>>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    confirmar_em(estado, empresa_id, formulario, esperado, Utc::now(), validador, cliente).await
}

/// Como [`confirmar`], com a data que decide se o certificado está vencido. A nota autorizada ou
/// denegada é gravada na pasta das notas depois do desfecho, já sem ocupar o emitente (spec 0009).
pub async fn confirmar_em<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    formulario: FormularioEmissao,
    esperado: Esperado,
    agora: DateTime<Utc>,
    validador: &V,
    cliente: F,
) -> R<ComAviso<Nota>>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    // Desde antes do envio: "Bloquear" não fecha o banco entre o desfecho e a gravação.
    let _gravacao = GravacaoEmAndamento::marcar(estado);
    let nota = confirmar_sem_pasta(estado, empresa_id, formulario, esperado, agora, validador, cliente).await?;
    Ok(arquivamento::apos_emissao(estado, nota).await)
}

async fn confirmar_sem_pasta<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    formulario: FormularioEmissao,
    esperado: Esperado,
    agora: DateTime<Utc>,
    validador: &V,
    cliente: F,
) -> R<Nota>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    let sessao = estado.sessao()?;
    // Antes do primeiro `await`: segunda emissão, consulta ou "Bloquear" já veem esta (R13).
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    let motivos = motivos_de_bloqueio(banco, &sessao, empresa_id, agora).await?;
    if !motivos.is_empty() {
        return Err(motivos.join("; "));
    }
    let ambiente = banco.empresa(empresa_id).await.map_err(texto)?.ambiente;
    if ambiente != esperado.ambiente {
        return Err(format!(
            "o emitente agora está em {}; revise a nota de novo",
            ambiente.nome()
        ));
    }
    let n = banco.numeracao(empresa_id, ambiente).await.map_err(texto)?;
    if n.serie != esperado.serie || n.proximo_numero != esperado.numero {
        return Err(format!(
            "a numeração mudou desde a revisão (agora a série é {} e o próximo número é {}); revise a nota de novo",
            n.serie, n.proximo_numero
        ));
    }
    // De novo com o `dhEmi` que vai na nota: o ano pode ter virado durante a revisão.
    let emissao = dh_emi(agora);
    barreira::exigir_regras_vigentes(ambiente, emissao)?;
    let numero = NumeroNf::new(u64::from(n.proximo_numero)).map_err(texto)?;
    let montada = montar(
        banco,
        empresa_id,
        &formulario,
        ambiente,
        n.serie,
        n.proximo_numero,
        gerar_cnf(numero),
        emissao,
    )
    .await?;
    let certificado = certificado(&sessao, empresa_id).await?;
    let assinada = assinar(montada, &certificado, validador)?;
    // O cliente antes da reserva: certificado recusado no mTLS não consome número.
    let sefaz = cliente(&certificado, ambiente)?;
    let json = serde_json::to_string(&formulario).map_err(texto)?;
    let emitida_em = emissao.to_rfc3339();
    let (nota_id, tentativa_id) = banco
        .reservar_numero(
            empresa_id,
            ambiente,
            n.serie,
            n.proximo_numero,
            &dados_tentativa(&assinada, &json, &emitida_em),
        )
        .await
        .map_err(texto)?;
    enviar_e_registrar(banco, &sefaz, validador, nota_id, tentativa_id, &assinada).await
}

/// A nota de `nota_id`, conferindo que é do emitente (o id vem da tela).
async fn nota_do_emitente(banco: &Banco, empresa_id: i64, nota_id: i64) -> R<Nota> {
    let nota = banco.nota(nota_id).await.map_err(texto)?;
    if nota.empresa_id != empresa_id {
        return Err("esta nota não é do emitente escolhido".into());
    }
    Ok(nota)
}

/// Reenvia a nota rejeitada (R9) com o formulário corrigido: mesma série e mesmo número, chave
/// nova (outro cNF e, se mudou, outro conteúdo), no ambiente da nota, onde o número está reservado,
/// e só com o emitente nesse ambiente (spec 0008). Só a rejeitada reenviável.
pub async fn reenviar<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    nota_id: i64,
    formulario: FormularioEmissao,
    validador: &V,
    cliente: F,
) -> R<ComAviso<Nota>>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    reenviar_em(estado, empresa_id, nota_id, formulario, Utc::now(), validador, cliente).await
}

/// Como [`reenviar`], com o relógio injetado (validade do certificado, regras do IBS/CBS e barreira de 2029).
pub async fn reenviar_em<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    nota_id: i64,
    formulario: FormularioEmissao,
    agora: DateTime<Utc>,
    validador: &V,
    cliente: F,
) -> R<ComAviso<Nota>>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    let _gravacao = GravacaoEmAndamento::marcar(estado);
    let nota = reenviar_sem_pasta(estado, empresa_id, nota_id, formulario, agora, validador, cliente).await?;
    Ok(arquivamento::apos_emissao(estado, nota).await)
}

async fn reenviar_sem_pasta<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    nota_id: i64,
    formulario: FormularioEmissao,
    agora: DateTime<Utc>,
    validador: &V,
    cliente: F,
) -> R<Nota>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    let sessao = estado.sessao()?;
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    let nota = nota_do_emitente(banco, empresa_id, nota_id).await?;
    if nota.situacao != Situacao::Rejeitada || !nota.reenviavel {
        return Err("só a nota rejeitada que pode ser reenviada aceita o reenvio".into());
    }
    // O reenvio é uma emissão: só sai com o emitente no ambiente da nota, onde o número está
    // reservado (spec 0008, R6 e restrições; ADR 0011).
    let ambiente = banco.empresa(empresa_id).await.map_err(texto)?.ambiente;
    if nota.ambiente != ambiente {
        return Err(format!(
            "esta nota é de {}, e o emitente está em {}; volte para {} para reenviá-la",
            nota.ambiente.nome(),
            ambiente.nome(),
            nota.ambiente.nome()
        ));
    }
    let motivos = motivos_de_bloqueio(banco, &sessao, empresa_id, agora).await?;
    if !motivos.is_empty() {
        return Err(motivos.join("; "));
    }
    // Em Produção, a barreira de 2029 vale também para o reenvio.
    let emissao = dh_emi(agora);
    barreira::exigir_regras_vigentes(nota.ambiente, emissao)?;
    let numero = NumeroNf::new(u64::from(nota.numero)).map_err(texto)?;
    let anteriores: Vec<String> = banco
        .tentativas(nota_id)
        .await
        .map_err(texto)?
        .into_iter()
        .map(|t| t.chave)
        .collect();
    let certificado = certificado(&sessao, empresa_id).await?;
    // Outro cNF a cada tentativa; a chave nunca repete a de uma tentativa anterior.
    let assinada = loop {
        let montada = montar(
            banco,
            empresa_id,
            &formulario,
            nota.ambiente,
            nota.serie,
            nota.numero,
            gerar_cnf(numero),
            emissao,
        )
        .await?;
        let assinada = assinar(montada, &certificado, validador)?;
        if !anteriores.contains(&assinada.chave.as_str().to_owned()) {
            break assinada;
        }
    };
    let sefaz = cliente(&certificado, nota.ambiente)?;
    let json = serde_json::to_string(&formulario).map_err(texto)?;
    let emitida_em = emissao.to_rfc3339();
    let tentativa_id = banco
        .nova_tentativa(nota_id, &dados_tentativa(&assinada, &json, &emitida_em))
        .await
        .map_err(texto)?;
    enviar_e_registrar(banco, &sefaz, validador, nota_id, tentativa_id, &assinada).await
}

/// "Consultar na SEFAZ" da nota incerta (R10): consulta pela chave da última tentativa ou, se o
/// envio voltou com 539 (no lote, no `protNFe` ou no recibo), pela chave do `xMotivo`. Nunca reenvia.
pub async fn consultar<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    nota_id: i64,
    validador: &V,
    cliente: F,
) -> R<ComAviso<Nota>>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    let _gravacao = GravacaoEmAndamento::marcar(estado);
    let nota = consultar_sem_pasta(estado, empresa_id, nota_id, validador, cliente).await?;
    Ok(arquivamento::apos_emissao(estado, nota).await)
}

async fn consultar_sem_pasta<S, F, V>(
    estado: &Estado,
    empresa_id: i64,
    nota_id: i64,
    validador: &V,
    cliente: F,
) -> R<Nota>
where
    S: Sefaz,
    F: FnOnce(&CertificadoA1, Ambiente) -> R<S>,
    V: ValidadorXsd,
{
    let sessao = estado.sessao()?;
    let _em_andamento = EmAndamento::marcar(estado, empresa_id)?;
    let banco = &sessao.banco;
    let nota = nota_do_emitente(banco, empresa_id, nota_id).await?;
    if nota.situacao != Situacao::Incerta {
        return Err("só a nota em situação incerta é consultada na SEFAZ".into());
    }
    let registradas = banco.tentativas(nota_id).await.map_err(texto)?;
    let ultima = registradas
        .iter()
        .find(|t| t.chave == nota.chave)
        .ok_or("a nota não tem a tentativa da sua chave")?;
    let mut tentativas = Vec::with_capacity(registradas.len());
    for t in &registradas {
        if let Some(nfe) = banco
            .xml_da_nota(nota_id, &t.chave, TipoXml::Nfe)
            .await
            .map_err(texto)?
        {
            tentativas.push((t.chave.clone(), nfe));
        }
    }
    // Os retornos do envio ficam guardados: a 539 e a chave do `xMotivo` não se perdem quando uma
    // consulta anterior deixou a nota ainda incerta.
    let motivo_539 = motivo_da_539(banco, nota_id, &nota.chave).await?;
    let origem_539 = motivo_539.is_some();
    let alvo = match motivo_539.as_deref().and_then(desfecho::chave_no_motivo) {
        Some(chave) => chave,
        None => ChaveAcesso::parse(&nota.chave).map_err(texto)?,
    };
    // O resultado vai para a tentativa consultada, se é desta nota: o histórico mostra o 100 na
    // tentativa autorizada, e a 539 fica na que voltou duplicada.
    let consultada = registradas.iter().find(|t| t.chave == alvo.as_str()).unwrap_or(ultima);
    // No ambiente da nota, mesmo que o emitente tenha trocado depois (spec 0008, R6).
    let pedido = nfe_xml::pedido_consulta_protocolo(nota.ambiente, &alvo);
    validador
        .validar(&pedido, Esquema::ConsSitNFe)
        .map_err(|e| format!("consulta recusada antes do envio: {e}"))?;
    let certificado = certificado(&sessao, empresa_id).await?;
    let sefaz = cliente(&certificado, nota.ambiente)?;
    let retorno = sefaz.enviar(Servico::ConsultaProtocolo, &pedido).await;
    let desfecho = desfecho::apos_consulta(alvo.as_str(), &tentativas, origem_539, &retorno);
    let retornos: Vec<(TipoXml, &str)> = match &retorno {
        Ok(xml) => vec![(TipoXml::ConsultaRet, xml.as_str())],
        Err(_) => Vec::new(),
    };
    let nota = banco
        .registrar_desfecho(nota_id, consultada.id, &retornos, &desfecho, "nfe_consultada")
        .await
        .map_err(texto)?;
    tracing::info!(
        nota_id,
        ambiente = nota.ambiente.texto(),
        situacao = nota.situacao.texto(),
        c_stat = nota.c_stat,
        "NF-e consultada"
    );
    Ok(nota)
}

/// `xMotivo` da 539 que a tentativa de `chave` recebeu, em qualquer formato: no lote do
/// `retEnviNFe`, no `protNFe` do `retEnviNFe` (envio síncrono) ou no `protNFe` da consulta do recibo.
async fn motivo_da_539(banco: &Banco, nota_id: i64, chave: &str) -> R<Option<String>> {
    let guardado = |tipo| banco.xml_da_nota(nota_id, chave, tipo);
    if let Some(r) = guardado(TipoXml::AutorizacaoRet)
        .await
        .map_err(texto)?
        .and_then(|xml| nfe_xml::ler_autorizacao(&xml).ok())
    {
        match &r.protocolo {
            Some(p) if p.chave == chave && p.situacao.c_stat == 539 => return Ok(Some(p.situacao.x_motivo.clone())),
            None if r.situacao.c_stat == 539 => return Ok(Some(r.situacao.x_motivo)),
            _ => {}
        }
    }
    Ok(guardado(TipoXml::ReciboRet)
        .await
        .map_err(texto)?
        .and_then(|xml| nfe_xml::ler_consulta_recibo(&xml).ok())
        .and_then(|r| {
            r.protocolos
                .into_iter()
                .find(|p| p.chave == chave && p.situacao.c_stat == 539)
        })
        .map(|p| p.situacao.x_motivo))
}

/// Notas do emitente no ambiente pedido; sem ambiente, no ambiente atual do emitente (spec 0008,
/// R11).
pub async fn listar(estado: &Estado, empresa_id: i64, ambiente: Option<Ambiente>) -> R<Vec<Nota>> {
    buscar(estado, empresa_id, ambiente, "", None).await
}

/// O ambiente pedido ou, sem ele, o atual do emitente.
async fn ambiente_ou_atual(banco: &Banco, empresa_id: i64, ambiente: Option<Ambiente>) -> R<Ambiente> {
    match ambiente {
        Some(a) => Ok(a),
        None => Ok(banco.empresa(empresa_id).await.map_err(texto)?.ambiente),
    }
}

/// Como [`listar`], só com as notas que casam com o termo (destinatário, número ou chave) e com o
/// mês de emissão "AAAA-MM", em Brasília (spec 0016, R7 a R9).
pub async fn buscar(
    estado: &Estado,
    empresa_id: i64,
    ambiente: Option<Ambiente>,
    termo: &str,
    mes: Option<&str>,
) -> R<Vec<Nota>> {
    let banco = &estado.sessao()?.banco;
    let mes = match mes.filter(|m| !m.is_empty()) {
        Some(m) => Some(Mes::parse(m).ok_or_else(|| format!("mês inválido: {m:?}"))?),
        None => None,
    };
    let ambiente = ambiente_ou_atual(banco, empresa_id, ambiente).await?;
    banco
        .buscar_notas(empresa_id, ambiente, termo, mes)
        .await
        .map_err(texto)
}

/// Meses com nota do emitente no ambiente, do mais recente para o mais antigo (spec 0016, R8).
pub async fn meses(estado: &Estado, empresa_id: i64, ambiente: Option<Ambiente>) -> R<Vec<Mes>> {
    let banco = &estado.sessao()?.banco;
    let ambiente = ambiente_ou_atual(banco, empresa_id, ambiente).await?;
    banco.meses_das_notas(empresa_id, ambiente).await.map_err(texto)
}

/// Detalhe da nota (R11): chave, protocolo, histórico de tentativas e o que se pode fazer com ela.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetalheNota {
    pub nota: Nota,
    pub tentativas: Vec<Tentativa>,
    /// Formulário da última tentativa, para corrigir a rejeitada.
    pub formulario: Option<FormularioEmissao>,
    /// Quantidade de itens da nota (spec 0004, R7).
    pub quantidade_itens: Option<usize>,
    pub pode_reenviar: bool,
    pub pode_consultar: bool,
    pub pode_exportar: bool,
    /// Autorizada sem cancelamento pendente (spec 0005, R1).
    pub pode_cancelar: bool,
    /// Cancelamento incerto: só a consulta pela chave resolve (spec 0005, R6).
    pub pode_consultar_cancelamento: bool,
    /// Histórico dos pedidos de cancelamento, do primeiro para o último (spec 0005, R8).
    pub eventos: Vec<Cancelamento>,
    /// Autorizada sem evento pendente e com menos de 20 cartas registradas (spec 0006, R1).
    pub pode_corrigir: bool,
    /// Carta de correção incerta: só a consulta pela chave resolve (spec 0006, R6).
    pub pode_consultar_carta_correcao: bool,
    /// Histórico dos pedidos de carta de correção, do primeiro para o último (spec 0006, R8).
    pub cartas_correcao: Vec<CartaCorrecao>,
    /// Autorizada com o destinatário ativo no emitente da nota (spec 0010, R17).
    pub pode_emitir_outra: bool,
    /// Formulário legível numa nota autorizada, cancelada, denegada ou rejeitada sem reenvio: a
    /// tela Emitir pode abrir com uma cópia dela (spec 0016, R1).
    pub pode_copiar: bool,
}

pub async fn detalhe(estado: &Estado, nota_id: i64) -> R<DetalheNota> {
    let banco = estado.sessao()?.banco;
    let nota = banco.nota(nota_id).await.map_err(texto)?;
    let tentativas = banco.tentativas(nota_id).await.map_err(texto)?;
    let formulario: Option<FormularioEmissao> = serde_json::from_str(&nota.formulario).ok();
    let eventos = banco.cancelamentos(nota_id).await.map_err(texto)?;
    let pendente = eventos.iter().find(|c| {
        matches!(
            c.situacao,
            SituacaoCancelamento::Enviando | SituacaoCancelamento::Incerto
        )
    });
    let cartas_correcao = banco.cartas_correcao(nota_id).await.map_err(texto)?;
    let carta_pendente = cartas_correcao.iter().find(|c| {
        matches!(
            c.situacao,
            SituacaoCartaCorrecao::Enviando | SituacaoCartaCorrecao::Incerto
        )
    });
    let registradas = cartas_correcao
        .iter()
        .filter(|c| c.situacao == SituacaoCartaCorrecao::Registrado)
        .count();
    // R7: um evento pendente por nota.
    let sem_pendente = pendente.is_none() && carta_pendente.is_none();
    let pode_emitir_outra = match &formulario {
        Some(f) if nota.situacao == Situacao::Autorizada => {
            // Destinatário que não existe mais (ou erro ao lê-lo) só esconde o botão.
            banco
                .destinatario(f.destinatario_id)
                .await
                .is_ok_and(|d| d.ativo && d.empresa_id == nota.empresa_id)
        }
        _ => false,
    };
    let pode_copiar = formulario.is_some()
        && match nota.situacao {
            Situacao::Autorizada | Situacao::Cancelada | Situacao::Denegada => true,
            Situacao::Rejeitada => !nota.reenviavel,
            Situacao::Enviando | Situacao::Incerta => false,
        };
    Ok(DetalheNota {
        pode_emitir_outra,
        pode_copiar,
        quantidade_itens: formulario.as_ref().map(|f| f.itens.len()),
        formulario,
        pode_reenviar: nota.situacao == Situacao::Rejeitada && nota.reenviavel,
        pode_consultar: nota.situacao == Situacao::Incerta,
        pode_exportar: match nota.situacao {
            Situacao::Autorizada => pendente.is_none(),
            Situacao::Denegada | Situacao::Cancelada => true,
            _ => false,
        },
        pode_cancelar: nota.situacao == Situacao::Autorizada && sem_pendente,
        pode_consultar_cancelamento: pendente.is_some_and(|c| c.situacao == SituacaoCancelamento::Incerto),
        pode_corrigir: nota.situacao == Situacao::Autorizada
            && sem_pendente
            && registradas < usize::from(MAXIMO_CARTAS),
        pode_consultar_carta_correcao: carta_pendente.is_some_and(|c| c.situacao == SituacaoCartaCorrecao::Incerto),
        eventos,
        cartas_correcao,
        nota,
        tentativas,
    })
}
