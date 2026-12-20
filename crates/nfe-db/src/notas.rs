//! Notas emitidas no app, as tentativas de cada uma e os XMLs, só no banco cifrado (spec 0003,
//! R2, R7 a R11; ADR 0009).
//!
//! O banco não interpreta XML: quem emite decide o desfecho e manda gravar. As regras que ficam
//! aqui são as de estado: a reserva do número com compare-and-swap, o reenvio só da rejeitada
//! reenviável, nenhuma emissão nova com nota pendente e a nota interrompida que vira incerta.

use std::collections::{BTreeSet, HashSet};

use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::busca::{Mes, TermoNota};
use crate::empresas::{Ambiente, ambiente_de, ambiente_do_emitente};
use crate::numeracao::{NUMERO_MAXIMO, Numeracao, gravar_numeracao, numeracao_em};
use crate::{Banco, ErroBanco, Resultado, agora, auditar_em};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Situacao {
    Enviando,
    Autorizada,
    Denegada,
    Rejeitada,
    Incerta,
    /// Autorizada com cancelamento registrado. Derivada da tabela `cancelamento`: `nota.situacao`
    /// continua `autorizada` (ADR 0010).
    Cancelada,
}

impl Situacao {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Enviando => "enviando",
            Self::Autorizada => "autorizada",
            Self::Denegada => "denegada",
            Self::Rejeitada => "rejeitada",
            Self::Incerta => "incerta",
            Self::Cancelada => "cancelada",
        }
    }

    fn de(s: &str) -> Resultado<Self> {
        Ok(match s {
            "enviando" => Self::Enviando,
            "autorizada" => Self::Autorizada,
            "denegada" => Self::Denegada,
            "rejeitada" => Self::Rejeitada,
            "incerta" => Self::Incerta,
            "cancelada" => Self::Cancelada,
            outro => return Err(ErroBanco::DadoInvalido(format!("situação {outro:?}"))),
        })
    }
}

/// Tipo de XML guardado de uma tentativa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoXml {
    /// NF-e assinada, exatamente como foi enviada.
    Nfe,
    AutorizacaoRet,
    ReciboRet,
    ConsultaRet,
    ProcNfe,
}

impl TipoXml {
    fn texto(self) -> &'static str {
        match self {
            Self::Nfe => "nfe",
            Self::AutorizacaoRet => "autorizacao-ret",
            Self::ReciboRet => "recibo-ret",
            Self::ConsultaRet => "consulta-ret",
            Self::ProcNfe => "procNFe",
        }
    }
}

/// O que se grava junto com a reserva do número ou com uma tentativa nova.
#[derive(Debug, Clone)]
pub struct DadosTentativa<'a> {
    pub chave: &'a str,
    pub nfe_assinada: &'a str,
    pub destinatario_nome: &'a str,
    pub valor_total_centavos: u64,
    /// `dhEmi` (RFC 3339).
    pub emitida_em: &'a str,
    /// Formulário da emissão em JSON.
    pub formulario: &'a str,
}

/// Desfecho de um envio ou de uma consulta, já interpretado por quem emite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desfecho {
    /// `procNFe` montado com a NF-e da tentativa de `chave` (pode ser uma tentativa anterior da
    /// mesma nota, na 539).
    Autorizada {
        chave: String,
        protocolo: String,
        c_stat: u16,
        x_motivo: String,
        proc_nfe: String,
    },
    Denegada {
        chave: String,
        protocolo: String,
        c_stat: u16,
        x_motivo: String,
        proc_nfe: String,
    },
    Rejeitada {
        c_stat: Option<u16>,
        x_motivo: String,
        /// `false` quando o número foi consumido fora do app (539 com chave alheia).
        reenviavel: bool,
        falha: Option<String>,
    },
    Incerta {
        c_stat: Option<u16>,
        x_motivo: String,
        falha: Option<String>,
    },
}

impl Desfecho {
    pub fn situacao(&self) -> Situacao {
        match self {
            Self::Autorizada { .. } => Situacao::Autorizada,
            Self::Denegada { .. } => Situacao::Denegada,
            Self::Rejeitada { .. } => Situacao::Rejeitada,
            Self::Incerta { .. } => Situacao::Incerta,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Nota {
    pub id: i64,
    pub empresa_id: i64,
    /// Ambiente em que a nota foi emitida: decide o `tpAmb` e o endereço da consulta e dos eventos
    /// (spec 0008, R6).
    pub ambiente: Ambiente,
    pub serie: u16,
    pub numero: u32,
    pub situacao: Situacao,
    pub reenviavel: bool,
    pub destinatario_nome: String,
    pub valor_total_centavos: u64,
    pub emitida_em: String,
    pub chave: String,
    pub protocolo: Option<String>,
    pub c_stat: Option<u16>,
    pub x_motivo: Option<String>,
    #[serde(skip)]
    pub formulario: String,
    /// Tem ao menos uma carta de correção registrada (spec 0006, R8: selo "CC-e" na lista).
    pub tem_carta_correcao: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tentativa {
    pub id: i64,
    pub chave: String,
    pub criada_em: String,
    pub c_stat: Option<u16>,
    pub x_motivo: Option<String>,
    pub falha: Option<String>,
}

/// A situação lida é a derivada: a autorizada com cancelamento `registrado` é "cancelada" (ADR 0010).
/// Filtros em `WHERE` sobre `situacao` continuam vendo a coluna, onde ela é `autorizada`.
const SELECT_NOTA: &str = "SELECT id, empresa_id, serie, numero,
    CASE WHEN EXISTS (SELECT 1 FROM cancelamento c WHERE c.nota_id = nota.id AND c.situacao = 'registrado')
        THEN 'cancelada' ELSE situacao END AS situacao_lida,
    reenviavel, destinatario_nome, valor_total_centavos, emitida_em, chave, protocolo, c_stat, x_motivo, formulario,
    EXISTS (SELECT 1 FROM carta_correcao cc WHERE cc.nota_id = nota.id AND cc.situacao = 'registrado')
        AS tem_carta_correcao,
    ambiente
    FROM nota";

fn nota_de(r: &SqliteRow) -> Resultado<Nota> {
    Ok(Nota {
        id: r.get(0),
        empresa_id: r.get(1),
        serie: r.get(2),
        numero: r.get(3),
        situacao: Situacao::de(&r.get::<String, _>(4))?,
        reenviavel: r.get(5),
        destinatario_nome: r.get(6),
        valor_total_centavos: u64::try_from(r.get::<i64, _>(7)).map_err(|e| ErroBanco::DadoInvalido(e.to_string()))?,
        emitida_em: r.get(8),
        chave: r.get(9),
        protocolo: r.get(10),
        c_stat: r.get(11),
        x_motivo: r.get(12),
        formulario: r.get(13),
        tem_carta_correcao: r.get(14),
        ambiente: ambiente_de(&r.get::<String, _>(15))?,
    })
}

fn centavos(v: u64) -> Resultado<i64> {
    i64::try_from(v).map_err(|_| ErroBanco::Regra("valor grande demais".into()))
}

/// Nota incerta ou em envio no emitente impede emissão nova (R10).
async fn exigir_sem_pendente(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, empresa_id: i64) -> Resultado<()> {
    let pendente = sqlx::query(
        "SELECT serie, numero FROM nota WHERE empresa_id = ? AND situacao IN ('incerta', 'enviando') LIMIT 1",
    )
    .bind(empresa_id)
    .fetch_optional(&mut **tx)
    .await?;
    match pendente {
        Some(r) => Err(ErroBanco::Regra(format!(
            "a nota série {} número {} está em situação incerta: use \"Consultar na SEFAZ\" antes de emitir outra",
            r.get::<i64, _>(0),
            r.get::<i64, _>(1)
        ))),
        None => Ok(()),
    }
}

async fn inserir_tentativa(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    nota_id: i64,
    dados: &DadosTentativa<'_>,
) -> Resultado<i64> {
    let id: i64 = sqlx::query("INSERT INTO tentativa (nota_id, chave, criada_em) VALUES (?, ?, ?) RETURNING id")
        .bind(nota_id)
        .bind(dados.chave)
        .bind(agora())
        .fetch_one(&mut **tx)
        .await?
        .get(0);
    inserir_xml(tx, id, TipoXml::Nfe, dados.nfe_assinada).await?;
    Ok(id)
}

async fn inserir_xml(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    tentativa_id: i64,
    tipo: TipoXml,
    xml: &str,
) -> Resultado<()> {
    sqlx::query("INSERT INTO nota_xml (tentativa_id, tipo, xml, gravado_em) VALUES (?, ?, ?, ?)")
        .bind(tentativa_id)
        .bind(tipo.texto())
        .bind(xml)
        .bind(agora())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Banco {
    /// Reserva o número e grava a NF-e assinada numa transação só, antes do envio (R2, R7). O
    /// emitente tem de estar no ambiente esperado, e o número esperado tem de ser o próximo dele
    /// nesse ambiente, na série esperada (spec 0008, R2): se outra mudança passou na frente, nada é
    /// gravado. Devolve `(nota_id, tentativa_id)`.
    pub async fn reservar_numero(
        &self,
        empresa_id: i64,
        ambiente: Ambiente,
        serie: u16,
        numero: u32,
        dados: &DadosTentativa<'_>,
    ) -> Resultado<(i64, i64)> {
        let mut tx = self.transacao().await?;
        let atual = ambiente_do_emitente(&mut tx, empresa_id).await?;
        // Defesa: a revisão já recusa o emitente marcado (spec 0021, R6).
        if crate::transferencia::conferir_pendente(&mut tx, empresa_id).await? {
            return Err(ErroBanco::Regra(
                crate::transferencia::MENSAGEM_CONFERIR_NUMERACAO.into(),
            ));
        }
        if atual != ambiente {
            return Err(ErroBanco::Regra(format!(
                "o emitente agora está em {}; revise a nota de novo",
                atual.nome()
            )));
        }
        let Numeracao {
            serie: serie_atual,
            proximo_numero: proximo,
        } = numeracao_em(&mut tx, empresa_id, ambiente).await?;
        if (serie_atual, proximo) != (serie, numero) {
            return Err(ErroBanco::Regra(format!(
                "a numeração mudou (agora série {serie_atual}, número {proximo}); revise a nota de novo"
            )));
        }
        if numero >= NUMERO_MAXIMO {
            return Err(ErroBanco::Regra("a numeração desta série chegou ao fim".into()));
        }
        exigir_sem_pendente(&mut tx, empresa_id).await?;
        let agora = agora();
        let nota_id: i64 = sqlx::query(
            "INSERT INTO nota (empresa_id, ambiente, serie, numero, situacao, destinatario_nome,
                 valor_total_centavos, emitida_em, chave, formulario, atualizada_em)
             VALUES (?, ?, ?, ?, 'enviando', ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(empresa_id)
        .bind(ambiente.texto())
        .bind(serie)
        .bind(numero)
        .bind(dados.destinatario_nome)
        .bind(centavos(dados.valor_total_centavos)?)
        .bind(dados.emitida_em)
        .bind(dados.chave)
        .bind(dados.formulario)
        .bind(&agora)
        .fetch_one(&mut *tx)
        .await?
        .get(0);
        let tentativa_id = inserir_tentativa(&mut tx, nota_id, dados).await?;
        let proxima = Numeracao {
            serie,
            proximo_numero: numero + 1,
        };
        gravar_numeracao(&mut tx, empresa_id, ambiente, proxima).await?;
        tx.commit().await?;
        Ok((nota_id, tentativa_id))
    }

    /// Nova tentativa de uma nota rejeitada reenviável, com o mesmo número e outra chave (R9). A
    /// nota volta a `enviando`. Devolve o id da tentativa.
    pub async fn nova_tentativa(&self, nota_id: i64, dados: &DadosTentativa<'_>) -> Resultado<i64> {
        let mut tx = self.transacao().await?;
        let r = sqlx::query("SELECT empresa_id, situacao, reenviavel FROM nota WHERE id = ?")
            .bind(nota_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ErroBanco::NaoEncontrado("nota"))?;
        let empresa_id: i64 = r.get(0);
        if Situacao::de(&r.get::<String, _>(1))? != Situacao::Rejeitada || !r.get::<bool, _>(2) {
            return Err(ErroBanco::Regra(
                "só a nota rejeitada pode ser corrigida e reenviada".into(),
            ));
        }
        exigir_sem_pendente(&mut tx, empresa_id).await?;
        let tentativa_id = inserir_tentativa(&mut tx, nota_id, dados).await?;
        sqlx::query(
            "UPDATE nota SET situacao = 'enviando', reenviavel = 0, destinatario_nome = ?, valor_total_centavos = ?,
                 emitida_em = ?, chave = ?, formulario = ?, c_stat = NULL, x_motivo = NULL, atualizada_em = ?
             WHERE id = ?",
        )
        .bind(dados.destinatario_nome)
        .bind(centavos(dados.valor_total_centavos)?)
        .bind(dados.emitida_em)
        .bind(dados.chave)
        .bind(dados.formulario)
        .bind(agora())
        .bind(nota_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(tentativa_id)
    }

    /// Grava os retornos na tentativa e o desfecho na nota, com a auditoria (`acao` é
    /// `nfe_enviada` ou `nfe_consultada`). Na autorizada e na denegada, o `procNFe` vai para a
    /// tentativa da chave do desfecho, que precisa ser desta nota.
    pub async fn registrar_desfecho(
        &self,
        nota_id: i64,
        tentativa_id: i64,
        retornos: &[(TipoXml, &str)],
        desfecho: &Desfecho,
        acao: &str,
    ) -> Resultado<Nota> {
        let nota = self.nota(nota_id).await?;
        let mut tx = self.transacao().await?;
        for (tipo, xml) in retornos {
            inserir_xml(&mut tx, tentativa_id, *tipo, xml).await?;
        }
        let (c_stat, x_motivo, falha) = match desfecho {
            Desfecho::Autorizada { c_stat, x_motivo, .. } | Desfecho::Denegada { c_stat, x_motivo, .. } => {
                (Some(*c_stat), x_motivo.clone(), None)
            }
            Desfecho::Rejeitada {
                c_stat,
                x_motivo,
                falha,
                ..
            }
            | Desfecho::Incerta {
                c_stat,
                x_motivo,
                falha,
            } => (*c_stat, x_motivo.clone(), falha.clone()),
        };
        sqlx::query("UPDATE tentativa SET c_stat = ?, x_motivo = ?, falha = ? WHERE id = ? AND nota_id = ?")
            .bind(c_stat)
            .bind(&x_motivo)
            .bind(&falha)
            .bind(tentativa_id)
            .bind(nota_id)
            .execute(&mut *tx)
            .await?;
        let mut chave = nota.chave.clone();
        let mut protocolo = None;
        let mut reenviavel = false;
        match desfecho {
            Desfecho::Autorizada {
                chave: c,
                protocolo: p,
                proc_nfe,
                ..
            }
            | Desfecho::Denegada {
                chave: c,
                protocolo: p,
                proc_nfe,
                ..
            } => {
                let da_chave: i64 = sqlx::query("SELECT id FROM tentativa WHERE nota_id = ? AND chave = ?")
                    .bind(nota_id)
                    .bind(c)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| ErroBanco::Regra("a chave autorizada não é de uma tentativa desta nota".into()))?
                    .get(0);
                inserir_xml(&mut tx, da_chave, TipoXml::ProcNfe, proc_nfe).await?;
                chave = c.clone();
                protocolo = Some(p.clone());
            }
            Desfecho::Rejeitada { reenviavel: r, .. } => reenviavel = *r,
            Desfecho::Incerta { .. } => {}
        }
        sqlx::query(
            "UPDATE nota SET situacao = ?, reenviavel = ?, chave = ?, protocolo = ?, c_stat = ?, x_motivo = ?,
                 atualizada_em = ?
             WHERE id = ?",
        )
        .bind(desfecho.situacao().texto())
        .bind(reenviavel)
        .bind(&chave)
        .bind(&protocolo)
        .bind(c_stat)
        .bind(&x_motivo)
        .bind(agora())
        .bind(nota_id)
        .execute(&mut *tx)
        .await?;
        let resultado = match (c_stat, &falha) {
            (Some(c), _) => format!("cStat {c}"),
            (None, Some(f)) => format!("falha: {f}"),
            (None, None) => "sem retorno".into(),
        };
        let detalhe = format!(
            "ambiente {}, série {}, número {}, chave {chave}, {resultado}, {}",
            nota.ambiente.texto(),
            nota.serie,
            nota.numero,
            desfecho.situacao().texto()
        );
        auditar_em(&mut tx, acao, nota.empresa_id, &detalhe).await?;
        tx.commit().await?;
        self.nota(nota_id).await
    }

    pub async fn nota(&self, id: i64) -> Resultado<Nota> {
        let r = sqlx::query(&format!("{SELECT_NOTA} WHERE id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or(ErroBanco::NaoEncontrado("nota"))?;
        nota_de(&r)
    }

    /// Notas do emitente num ambiente, da mais recente para a mais antiga (spec 0003, R11; spec
    /// 0008, R11).
    pub async fn notas(&self, empresa_id: i64, ambiente: Ambiente) -> Resultado<Vec<Nota>> {
        sqlx::query(&format!(
            "{SELECT_NOTA} WHERE empresa_id = ? AND ambiente = ? ORDER BY id DESC"
        ))
        .bind(empresa_id)
        .bind(ambiente.texto())
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(nota_de)
        .collect()
    }

    /// Notas do emitente num ambiente que casam com o termo (spec 0016, R7) e, se houver, com o mês
    /// de emissão em Brasília (R8), na ordem de [`Banco::notas`]. A chave do termo vale para a chave
    /// de qualquer tentativa da nota, não só a atual. O filtro lê só as colunas que compara e carrega
    /// a nota inteira apenas das que casam; sem termo nem mês, é a lista de [`Banco::notas`].
    pub async fn buscar_notas(
        &self,
        empresa_id: i64,
        ambiente: Ambiente,
        termo: &str,
        mes: Option<Mes>,
    ) -> Resultado<Vec<Nota>> {
        let termo = TermoNota::novo(termo);
        if termo.vazio() && mes.is_none() {
            return self.notas(empresa_id, ambiente).await;
        }
        let com_a_chave: HashSet<i64> = match termo.chave() {
            Some(chave) => sqlx::query(
                "SELECT DISTINCT t.nota_id FROM tentativa t JOIN nota n ON n.id = t.nota_id
                 WHERE n.empresa_id = ? AND n.ambiente = ? AND t.chave = ?",
            )
            .bind(empresa_id)
            .bind(ambiente.texto())
            .bind(chave)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect(),
            None => HashSet::new(),
        };
        let ids: Vec<i64> = sqlx::query(
            "SELECT id, numero, destinatario_nome, emitida_em FROM nota
             WHERE empresa_id = ? AND ambiente = ? ORDER BY id DESC",
        )
        .bind(empresa_id)
        .bind(ambiente.texto())
        .fetch_all(self.pool())
        .await?
        .iter()
        .filter(|r| {
            termo.casa(r.get(0), r.get(1), &r.get::<String, _>(2), &com_a_chave)
                && mes.is_none_or(|m| Mes::de_emitida_em(&r.get::<String, _>(3)) == Some(m))
        })
        .map(|r| r.get(0))
        .collect();
        let mut notas = Vec::with_capacity(ids.len());
        // Em lotes, abaixo do limite de parâmetros do SQLite; cada lote na mesma ordem dos ids.
        for lote in ids.chunks(500) {
            let marcas = vec!["?"; lote.len()].join(", ");
            let sql = format!("{SELECT_NOTA} WHERE id IN ({marcas}) ORDER BY id DESC");
            let mut consulta = sqlx::query(&sql);
            for id in lote {
                consulta = consulta.bind(id);
            }
            for r in consulta.fetch_all(self.pool()).await? {
                notas.push(nota_de(&r)?);
            }
        }
        Ok(notas)
    }

    /// Meses (em Brasília) que têm nota do emitente no ambiente, do mais recente para o mais antigo
    /// (spec 0016, R8).
    pub async fn meses_das_notas(&self, empresa_id: i64, ambiente: Ambiente) -> Resultado<Vec<Mes>> {
        let meses: BTreeSet<Mes> = sqlx::query("SELECT emitida_em FROM nota WHERE empresa_id = ? AND ambiente = ?")
            .bind(empresa_id)
            .bind(ambiente.texto())
            .fetch_all(self.pool())
            .await?
            .iter()
            .filter_map(|r| Mes::de_emitida_em(&r.get::<String, _>(0)))
            .collect();
        Ok(meses.into_iter().rev().collect())
    }

    /// Histórico de tentativas da nota, da primeira para a última.
    pub async fn tentativas(&self, nota_id: i64) -> Resultado<Vec<Tentativa>> {
        Ok(sqlx::query(
            "SELECT id, chave, criada_em, c_stat, x_motivo, falha FROM tentativa WHERE nota_id = ? ORDER BY id",
        )
        .bind(nota_id)
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(|r| Tentativa {
            id: r.get(0),
            chave: r.get(1),
            criada_em: r.get(2),
            c_stat: r.get(3),
            x_motivo: r.get(4),
            falha: r.get(5),
        })
        .collect())
    }

    /// Último XML de um tipo guardado para a tentativa de `chave` desta nota.
    pub async fn xml_da_nota(&self, nota_id: i64, chave: &str, tipo: TipoXml) -> Resultado<Option<String>> {
        Ok(sqlx::query(
            "SELECT x.xml FROM nota_xml x JOIN tentativa t ON t.id = x.tentativa_id
             WHERE t.nota_id = ? AND t.chave = ? AND x.tipo = ? ORDER BY x.id DESC LIMIT 1",
        )
        .bind(nota_id)
        .bind(chave)
        .bind(tipo.texto())
        .fetch_optional(self.pool())
        .await?
        .map(|r| r.get(0)))
    }

    /// Há nota incerta (ou em envio) no emitente?
    pub async fn nota_pendente(&self, empresa_id: i64) -> Resultado<Option<Nota>> {
        sqlx::query(&format!(
            "{SELECT_NOTA} WHERE empresa_id = ? AND situacao IN ('incerta', 'enviando') ORDER BY id LIMIT 1"
        ))
        .bind(empresa_id)
        .fetch_optional(self.pool())
        .await?
        .as_ref()
        .map(nota_de)
        .transpose()
    }

    /// Notas que ficaram em `enviando` (o app fechou durante o envio) viram incertas. Chamar só na
    /// abertura do cofre, antes de qualquer emissão. Devolve quantas mudaram.
    pub async fn marcar_envios_interrompidos(&self) -> Resultado<u64> {
        let mut tx = self.transacao().await?;
        let interrompidas =
            sqlx::query("SELECT id, empresa_id, serie, numero, chave, ambiente FROM nota WHERE situacao = 'enviando'")
                .fetch_all(&mut *tx)
                .await?;
        for r in &interrompidas {
            sqlx::query(
                "UPDATE nota SET situacao = 'incerta', x_motivo = 'envio interrompido: o app fechou durante o envio',
                     atualizada_em = ? WHERE id = ?",
            )
            .bind(agora())
            .bind(r.get::<i64, _>(0))
            .execute(&mut *tx)
            .await?;
            let detalhe = format!(
                "ambiente {}, série {}, número {}, chave {}",
                r.get::<String, _>(5),
                r.get::<i64, _>(2),
                r.get::<i64, _>(3),
                r.get::<String, _>(4)
            );
            auditar_em(&mut tx, "nfe_envio_interrompido", r.get(1), &detalhe).await?;
        }
        tx.commit().await?;
        Ok(interrompidas.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::empresas::{FormularioEmpresa, NovaEmpresa};

    /// Restrição de desempenho da spec 0016: busca e meses em menos de 200 ms com 10.000 notas no
    /// emitente e no ambiente. As notas entram direto na tabela, numa transação só.
    #[tokio::test]
    async fn busca_de_notas_com_10000_notas_em_menos_de_200_ms() {
        let banco = Banco::em_memoria().await.unwrap();
        let formulario = FormularioEmpresa {
            cnpj: "11.222.333/0001-81".into(),
            razao_social: "EMPRESA TESTE LTDA".into(),
            logradouro: "Rua das Flores".into(),
            numero: "100".into(),
            bairro: "Centro".into(),
            codigo_municipio: "3550308".into(),
            uf: "SP".into(),
            cep: "01310-100".into(),
            ie: "110.042.490.114".into(),
            crt: 1,
            ..Default::default()
        };
        let empresa = match NovaEmpresa::de_formulario(formulario) {
            Ok(nova) => banco.cadastrar_empresa(&nova).await.unwrap().id,
            Err(e) => panic!("{e:?}"),
        };
        let mut tx = banco.transacao().await.unwrap();
        for i in 1..=10_000u32 {
            let chave = format!("3526121122233300018155001{i:09}1{i:09}");
            let id: i64 = sqlx::query(
                "INSERT INTO nota (empresa_id, ambiente, serie, numero, situacao, destinatario_nome,
                     valor_total_centavos, emitida_em, chave, formulario, atualizada_em)
                 VALUES (?, 'homologacao', 1, ?, 'autorizada', ?, 100, ?, ?, '{}', '')
                 RETURNING id",
            )
            .bind(empresa)
            .bind(i)
            .bind(format!("Cliente Número {i:05}"))
            .bind(format!("2026-{:02}-10T10:00:00-03:00", i % 12 + 1))
            .bind(&chave)
            .fetch_one(&mut *tx)
            .await
            .unwrap()
            .get(0);
            sqlx::query("INSERT INTO tentativa (nota_id, chave, criada_em) VALUES (?, ?, '')")
                .bind(id)
                .bind(&chave)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        // O app roda compilado em release; o `just check` mede o build de depuração, várias vezes
        // mais lento. A folga em depuração evita falha por máquina lenta sem regressão de verdade.
        let limite = Duration::from_millis(if cfg!(debug_assertions) { 600 } else { 200 });
        let h = Ambiente::Homologacao;

        let inicio = Instant::now();
        let achadas = banco.buscar_notas(empresa, h, "numero 09999", None).await.unwrap();
        let tempo = inicio.elapsed();
        assert_eq!(achadas.len(), 1);
        assert!(tempo < limite, "a busca por nome levou {tempo:?}");

        let chave = format!("3526121122233300018155001{:09}1{:09}", 4321, 4321);
        let inicio = Instant::now();
        let achadas = banco
            .buscar_notas(empresa, h, &chave, Mes::parse("2026-02"))
            .await
            .unwrap();
        let tempo = inicio.elapsed();
        assert_eq!(achadas.iter().map(|n| n.numero).collect::<Vec<_>>(), [4321]);
        assert!(tempo < limite, "a busca por chave e mês levou {tempo:?}");

        let inicio = Instant::now();
        let meses = banco.meses_das_notas(empresa, h).await.unwrap();
        let tempo = inicio.elapsed();
        assert_eq!(meses.len(), 12);
        assert!(tempo < limite, "os meses levaram {tempo:?}");
    }
}
