//! Exportação e importação de empresas entre máquinas (spec 0021; ADR 0015): o pacote de uma ou
//! mais empresas, a prévia e a gravação da importação, e a conferência da numeração.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::Row;

use nfe_core::{Cnpj, ErroCadastro};

use crate::destinatarios::{NovoDestinatario, atualizar_destinatario_em, inserir_destinatario_em};
use crate::empresas::{
    Ambiente, Empresa, NovaEmpresa, ambiente_do_emitente, atualizar_empresa_tx, id_pelo_cnpj, inserir_empresa_em,
};
use crate::numeracao::{NUMERO_MAXIMO, Numeracao, SERIE_MAXIMA, conferir_numeracao, gravar_numeracao};
use crate::pacote::{
    DestinatarioExportado, EmpresaExportada, NumeracaoExportada, Pacote, ProdutoExportado, formulario_destinatario,
    formulario_empresa, formulario_produto,
};
use crate::produtos::{NovoProduto, atualizar_produto_em, inserir_produto_em};
use crate::{Banco, ErroBanco, Resultado, agora, auditar_em};

/// Motivo da recusa da emissão pelo emitente marcado (R6).
pub const MENSAGEM_CONFERIR_NUMERACAO: &str = "confira a numeração deste emitente antes de emitir: ele foi importado de \
     outra máquina, que pode ter emitido números depois da exportação";

/// `cStat` da SEFAZ em operação: a conferência em Produção só passa com ele (R8).
pub const STATUS_EM_OPERACAO: u16 = 107;

/// Uma linha da prévia da importação (R5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemPrevia {
    /// Sem máscara: é a chave que o "Importar" devolve.
    pub cnpj: String,
    pub razao_social: String,
    pub ambiente: Ambiente,
    pub produtos: usize,
    pub destinatarios: usize,
    /// O CNPJ já tem cadastro neste computador, ativo ou desativado.
    pub ja_existe: bool,
}

/// O que a importação fez com uma empresa (R11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Importada {
    pub cnpj: String,
    pub criada: bool,
    pub produtos: usize,
    pub destinatarios: usize,
}

/// O emitente tem a marca de conferência da numeração?
pub(crate) async fn conferir_pendente(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
) -> Resultado<bool> {
    Ok(sqlx::query("SELECT conferir_numeracao FROM empresa WHERE id = ?")
        .bind(empresa_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ErroBanco::NaoEncontrado("empresa"))?
        .get(0))
}

/// O CNPJ do emitente do arquivo, sem máscara; inválido cita a posição da empresa no arquivo.
fn cnpj_do_arquivo(posicao: usize, e: &EmpresaExportada) -> Resultado<Cnpj> {
    Cnpj::parse(&e.emitente.cnpj).map_err(|erro| {
        ErroBanco::Regra(format!(
            "empresa {} do arquivo ({}), emitente: CNPJ: {erro}",
            posicao + 1,
            e.emitente.razao_social.trim()
        ))
    })
}

/// Uma empresa do arquivo já conferida com as regras do cadastro, pronta para gravar.
struct Validada<'a> {
    origem: &'a EmpresaExportada,
    nova: NovaEmpresa,
    /// Datas das alíquotas do arquivo; sem data, com a alíquota informada, vale o momento da
    /// importação.
    aliquotas_em: Option<String>,
    credito_em: Option<String>,
    numeracoes: Vec<(Ambiente, Numeracao)>,
    produtos: Vec<(NovoProduto, bool)>,
    destinatarios: Vec<(NovoDestinatario, bool)>,
}

/// Confere uma empresa do arquivo com as validações do cadastro (R10). O erro diz a empresa e o
/// item: `empresa 11.222.333/0001-81 (Razão), produto ABC: NCM: motivo`.
fn validar<'a>(cnpj: &Cnpj, e: &'a EmpresaExportada) -> Resultado<Validada<'a>> {
    let quem = format!("empresa {cnpj} ({})", e.emitente.razao_social.trim());
    let falha = |item: String, erro: ErroCadastro| ErroBanco::Regra(format!("{quem}, {item}: {erro}"));
    let nova = NovaEmpresa::de_formulario(e.emitente.clone()).map_err(|erro| falha("emitente".into(), erro))?;
    for (data, campo) in [
        (&e.aliquotas_sn_alteradas_em, "data das alíquotas do Simples"),
        (&e.p_cred_sn_alterado_em, "data do crédito do ICMS no Simples"),
    ] {
        if let Some(d) = data
            && chrono::DateTime::parse_from_rfc3339(d).is_err()
        {
            return Err(ErroBanco::Regra(format!("{quem}, emitente: {campo}: data inválida")));
        }
    }
    let mut ambientes = HashSet::new();
    let mut numeracoes = Vec::new();
    for n in &e.numeracoes {
        if !ambientes.insert(n.ambiente) {
            return Err(ErroBanco::Regra(format!(
                "{quem}, numeração: {} repetida no arquivo",
                n.ambiente.nome()
            )));
        }
        if n.serie > SERIE_MAXIMA || !(1..=NUMERO_MAXIMO).contains(&n.proximo_numero) {
            return Err(ErroBanco::Regra(format!(
                "{quem}, numeração de {}: série {} ou número {} fora da faixa",
                n.ambiente.nome(),
                n.serie,
                n.proximo_numero
            )));
        }
        numeracoes.push((
            n.ambiente,
            Numeracao {
                serie: n.serie,
                proximo_numero: n.proximo_numero,
            },
        ));
    }
    let mut codigos = HashSet::new();
    let mut produtos = Vec::with_capacity(e.produtos.len());
    for p in &e.produtos {
        let codigo = p.formulario.codigo.trim();
        let novo = NovoProduto::de_formulario(p.formulario.clone(), nova.crt)
            .map_err(|erro| falha(format!("produto {codigo}"), erro))?;
        if !codigos.insert(novo.codigo.clone()) {
            return Err(ErroBanco::Regra(format!(
                "{quem}, produto {codigo}: código repetido no arquivo"
            )));
        }
        produtos.push((novo, p.ativo));
    }
    let mut documentos = HashSet::new();
    let mut destinatarios = Vec::with_capacity(e.destinatarios.len());
    for d in &e.destinatarios {
        let documento = d.formulario.documento.trim();
        let novo = NovoDestinatario::de_formulario(d.formulario.clone())
            .map_err(|erro| falha(format!("destinatário {documento}"), erro))?;
        if !documentos.insert(novo.documento.as_str().to_owned()) {
            return Err(ErroBanco::Regra(format!(
                "{quem}, destinatário {documento}: documento repetido no arquivo"
            )));
        }
        destinatarios.push((novo, d.ativo));
    }
    let aliquotas_em = e
        .aliquotas_sn_alteradas_em
        .clone()
        .or_else(|| (nova.p_ibs_sn_e4.is_some() || nova.p_cbs_sn_e4.is_some()).then(agora));
    let credito_em = e
        .p_cred_sn_alterado_em
        .clone()
        .or_else(|| nova.p_cred_sn_e4.is_some().then(agora));
    Ok(Validada {
        origem: e,
        nova,
        aliquotas_em,
        credito_em,
        numeracoes,
        produtos,
        destinatarios,
    })
}

/// Os CNPJs do arquivo, na ordem, sem máscara. Recusa o arquivo sem empresas e o CNPJ repetido.
fn cnpjs_do_pacote(pacote: &Pacote) -> Resultado<Vec<Cnpj>> {
    if pacote.empresas.is_empty() {
        return Err(ErroBanco::Regra("o arquivo não tem empresas".into()));
    }
    let mut vistos = HashSet::new();
    pacote
        .empresas
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let cnpj = cnpj_do_arquivo(i, e)?;
            if !vistos.insert(cnpj.as_str().to_owned()) {
                return Err(ErroBanco::Regra(format!(
                    "a empresa {cnpj} aparece mais de uma vez no arquivo"
                )));
            }
            Ok(cnpj)
        })
        .collect()
}

/// Item criado pela importação, para gravar a situação do arquivo.
#[derive(Clone, Copy)]
enum Item {
    Produto(i64),
    Destinatario(i64),
}

/// Grava a situação (`ativo`) do item.
async fn definir_ativo(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, item: Item, ativo: bool) -> Resultado<()> {
    let (sql, id) = match item {
        Item::Produto(id) => ("UPDATE produto SET ativo = ?, atualizado_em = ? WHERE id = ?", id),
        Item::Destinatario(id) => ("UPDATE destinatario SET ativo = ?, atualizado_em = ? WHERE id = ?", id),
    };
    sqlx::query(sql)
        .bind(ativo)
        .bind(agora())
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Banco {
    /// O pacote das empresas `ids` (R2): o emitente, a numeração gravada de cada ambiente e todos
    /// os produtos e destinatários, com os desativados. Só empresas ativas, e cada uma passa pela
    /// validação da importação antes de sair.
    pub async fn pacote_de(&self, ids: &[i64]) -> Resultado<Pacote> {
        if ids.is_empty() {
            return Err(ErroBanco::Regra("marque pelo menos uma empresa".into()));
        }
        let mut vistos = HashSet::new();
        let mut empresas = Vec::new();
        for &id in ids.iter().filter(|id| vistos.insert(**id)) {
            let empresa = self.empresa(id).await?;
            if !empresa.ativa {
                return Err(ErroBanco::Regra(format!(
                    "a empresa {} está desativada; reative-a para exportar",
                    empresa.cnpj
                )));
            }
            let numeracoes = sqlx::query(
                "SELECT ambiente, serie, proximo_numero FROM numeracao WHERE empresa_id = ? ORDER BY ambiente",
            )
            .bind(id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(|r| {
                Ok(NumeracaoExportada {
                    ambiente: crate::empresas::ambiente_de(&r.get::<String, _>(0))?,
                    serie: r.get(1),
                    proximo_numero: r.get(2),
                })
            })
            .collect::<Resultado<Vec<_>>>()?;
            let produtos = self
                .produtos(id, true)
                .await?
                .iter()
                .map(|p| ProdutoExportado {
                    formulario: formulario_produto(p, empresa.crt),
                    ativo: p.ativo,
                })
                .collect();
            let destinatarios = self
                .destinatarios(id, true)
                .await?
                .iter()
                .map(|d| DestinatarioExportado {
                    formulario: formulario_destinatario(d),
                    ativo: d.ativo,
                })
                .collect();
            let exportada = EmpresaExportada {
                emitente: formulario_empresa(&empresa),
                ambiente: empresa.ambiente,
                aliquotas_sn_alteradas_em: empresa.aliquotas_sn_alteradas_em.clone(),
                p_cred_sn_alterado_em: empresa.p_cred_sn_alterado_em.clone(),
                numeracoes,
                produtos,
                destinatarios,
            };
            // O que a importação recusaria (R10) não sai no arquivo: um cadastro antigo, como o
            // produto do Simples sem CST do ICMS num emitente que passou ao CRT 3, é corrigido aqui.
            validar(&empresa.cnpj, &exportada).map_err(|e| match e {
                ErroBanco::Regra(motivo) => ErroBanco::Regra(format!("{motivo}; corrija o cadastro antes de exportar")),
                outro => outro,
            })?;
            empresas.push(exportada);
        }
        Ok(Pacote { empresas })
    }

    /// A prévia do arquivo aberto (R5): cada empresa com as contagens e se já existe aqui.
    pub async fn previa_importacao(&self, pacote: &Pacote) -> Resultado<Vec<ItemPrevia>> {
        let cnpjs = cnpjs_do_pacote(pacote)?;
        let mut itens = Vec::with_capacity(cnpjs.len());
        for (cnpj, e) in cnpjs.iter().zip(&pacote.empresas) {
            itens.push(ItemPrevia {
                cnpj: cnpj.as_str().to_owned(),
                razao_social: e.emitente.razao_social.trim().to_owned(),
                ambiente: e.ambiente,
                produtos: e.produtos.len(),
                destinatarios: e.destinatarios.len(),
                ja_existe: id_pelo_cnpj(self.pool(), cnpj).await?.is_some(),
            });
        }
        Ok(itens)
    }

    /// Importa as empresas `cnpjs` do pacote (R6, R9, R10). Primeiro confere tudo com as regras do
    /// cadastro, sem gravar; depois grava tudo numa transação só. Um item inválido recusa a
    /// importação inteira, com a empresa e o item na mensagem.
    pub async fn importar_empresas(&self, pacote: &Pacote, cnpjs: &[String]) -> Resultado<Vec<Importada>> {
        let todos = cnpjs_do_pacote(pacote)?;
        let mut marcados = HashSet::new();
        for c in cnpjs {
            let cnpj = Cnpj::parse(c).map_err(|e| ErroBanco::Regra(format!("CNPJ marcado: {e}")))?;
            if !todos.contains(&cnpj) {
                return Err(ErroBanco::Regra(format!("a empresa {cnpj} não está no arquivo")));
            }
            marcados.insert(cnpj);
        }
        if marcados.is_empty() {
            return Err(ErroBanco::Regra("marque pelo menos uma empresa".into()));
        }
        let validadas = todos
            .iter()
            .zip(&pacote.empresas)
            .filter(|(cnpj, _)| marcados.contains(*cnpj))
            .map(|(cnpj, e)| validar(cnpj, e))
            .collect::<Resultado<Vec<_>>>()?;

        let mut tx = self.transacao().await?;
        let mut importadas = Vec::with_capacity(validadas.len());
        for v in &validadas {
            let cnpj = &v.nova.cnpj;
            let (id, criada) = match id_pelo_cnpj(&mut *tx, cnpj).await? {
                Some(id) => {
                    Self::importar_existente(&mut tx, id, v).await?;
                    (id, false)
                }
                None => (self.importar_nova(&mut tx, v).await?, true),
            };
            let detalhe = format!(
                "{}; {} produtos, {} destinatários",
                if criada { "criada" } else { "atualizada" },
                v.produtos.len(),
                v.destinatarios.len()
            );
            auditar_em(&mut tx, "empresa_importada", id, &detalhe).await?;
            importadas.push(Importada {
                cnpj: cnpj.as_str().to_owned(),
                criada,
                produtos: v.produtos.len(),
                destinatarios: v.destinatarios.len(),
            });
        }
        tx.commit().await?;
        Ok(importadas)
    }

    /// "Conferir numeração" (R7): grava a série e o próximo número do ambiente atual pelas regras
    /// de [`Banco::alterar_numeracao`] (o número só sobe a partir do que veio no arquivo; a série
    /// fica fixa depois da primeira nota) e tira a marca. Em Produção, exige o `cStat` 107 da
    /// consulta feita na hora (R8); o serviço confere as outras travas da ativação antes.
    pub async fn conferir_numeracao_importada(
        &self,
        empresa_id: i64,
        nova: Numeracao,
        c_stat: Option<u16>,
    ) -> Resultado<Empresa> {
        let mut tx = self.transacao().await?;
        if !conferir_pendente(&mut tx, empresa_id).await? {
            return Err(ErroBanco::Regra("a numeração deste emitente já foi conferida".into()));
        }
        let ambiente = ambiente_do_emitente(&mut tx, empresa_id).await?;
        if ambiente == Ambiente::Producao && c_stat != Some(STATUS_EM_OPERACAO) {
            return Err(ErroBanco::Regra(
                "em Produção, a conferência exige o status 107 da SEFAZ-SP consultado agora".into(),
            ));
        }
        conferir_numeracao(&mut tx, empresa_id, ambiente, nova).await?;
        gravar_numeracao(&mut tx, empresa_id, ambiente, nova).await?;
        sqlx::query("UPDATE empresa SET conferir_numeracao = 0 WHERE id = ?")
            .bind(empresa_id)
            .execute(&mut *tx)
            .await?;
        let mut detalhe = format!(
            "ambiente {}; série {}; próximo número {}",
            ambiente.texto(),
            nova.serie,
            nova.proximo_numero
        );
        if let Some(c) = c_stat.filter(|_| ambiente == Ambiente::Producao) {
            detalhe.push_str(&format!("; status cStat {c}"));
        }
        auditar_em(&mut tx, "numeracao_conferida", empresa_id, &detalhe).await?;
        tx.commit().await?;
        self.empresa(empresa_id).await
    }

    /// Empresa nova (R6): no ambiente e com as datas do arquivo, a numeração de cada ambiente, os
    /// produtos e os destinatários com a situação de cada um, e a marca de conferência.
    async fn importar_nova(&self, tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, v: &Validada<'_>) -> Resultado<i64> {
        let id = inserir_empresa_em(
            tx,
            &v.nova,
            v.origem.ambiente,
            v.aliquotas_em.as_deref(),
            v.credito_em.as_deref(),
        )
        .await?;
        sqlx::query("UPDATE empresa SET conferir_numeracao = 1 WHERE id = ?")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        for (ambiente, n) in &v.numeracoes {
            gravar_numeracao(tx, id, *ambiente, *n).await?;
        }
        for (p, ativo) in &v.produtos {
            let pid = inserir_produto_em(tx, id, p).await?;
            if !ativo {
                definir_ativo(tx, Item::Produto(pid), false).await?;
            }
        }
        for (d, ativo) in &v.destinatarios {
            let did = inserir_destinatario_em(tx, id, d).await?;
            if !ativo {
                definir_ativo(tx, Item::Destinatario(did), false).await?;
            }
        }
        Ok(id)
    }

    /// Empresa que já existe (R9): os dados do arquivo, menos o ambiente; produtos pelo código e
    /// destinatários pelo documento, criados ou atualizados com a situação do arquivo. O que só
    /// existe no destino, o ambiente, a numeração, a marca e as notas ficam como estão. Desativada,
    /// volta ativa.
    async fn importar_existente(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        id: i64,
        v: &Validada<'_>,
    ) -> Resultado<()> {
        atualizar_empresa_tx(tx, id, &v.nova, v.aliquotas_em.as_deref(), v.credito_em.as_deref()).await?;
        sqlx::query("UPDATE empresa SET ativa = 1 WHERE id = ?")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        let produtos: HashMap<String, i64> = sqlx::query("SELECT codigo, id FROM produto WHERE empresa_id = ?")
            .bind(id)
            .fetch_all(&mut **tx)
            .await?
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        for (p, ativo) in &v.produtos {
            let pid = match produtos.get(&p.codigo) {
                Some(&pid) => {
                    atualizar_produto_em(tx, pid, id, p).await?;
                    pid
                }
                None => inserir_produto_em(tx, id, p).await?,
            };
            definir_ativo(tx, Item::Produto(pid), *ativo).await?;
        }
        let destinatarios: HashMap<String, i64> =
            sqlx::query("SELECT documento, id FROM destinatario WHERE empresa_id = ?")
                .bind(id)
                .fetch_all(&mut **tx)
                .await?
                .iter()
                .map(|r| (r.get(0), r.get(1)))
                .collect();
        for (d, ativo) in &v.destinatarios {
            let did = match destinatarios.get(d.documento.as_str()) {
                Some(&did) => {
                    atualizar_destinatario_em(tx, did, id, d).await?;
                    did
                }
                None => inserir_destinatario_em(tx, id, d).await?,
            };
            definir_ativo(tx, Item::Destinatario(did), *ativo).await?;
        }
        Ok(())
    }
}
