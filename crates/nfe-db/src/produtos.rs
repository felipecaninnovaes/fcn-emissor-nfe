//! Produtos por emitente (spec 0003, R4): código único no emitente, NCM com 8 dígitos, unidade e
//! preço unitário com até 4 casas, a tributação do produto (spec 0013) e o texto padrão do
//! `infAdProd` (spec 0018). Nunca são apagados.

use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use nfe_core::{
    AtividadeSimples, Cfop, ClassTrib, CodigoBeneficio, Crt, Csosn, CstIbsCbs, CstIcms, ErroCadastro, Exigencia,
    MAX_INF_AD_PROD, Ncm, Origem, aliquota_e4_opcional, decimal_e4, reducao_e4, texto_livre,
};

use crate::busca::{Pagina, Termo, ordenar_produtos, paginar};
use crate::empresas::{erro, invalido, texto_ate};
use crate::{Banco, ErroBanco, Resultado, agora, auditar_em};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormularioProduto {
    pub codigo: String,
    pub descricao: String,
    pub ncm: String,
    pub unidade: String,
    /// Com vírgula ou ponto, até 4 casas (`"12,50"`).
    pub preco: String,
    /// `cAtivSN` (01, 02, 03, 04 ou 90); sem escolha, 01 (spec 0012, R3).
    #[serde(default)]
    pub atividade_simples: Option<String>,
    // Tributação (spec 0013). Campo ausente fica com o padrão de R9 (`orig` 0, 5102/6102, CSOSN
    // 102, 000/000001); campo presente e vazio é recusado quando obrigatório. O CST do ICMS e os
    // campos que ele pede não têm padrão.
    /// `orig`, de 0 a 8 (R1).
    #[serde(default)]
    pub origem: Option<String>,
    /// CFOP dentro de SP, começa com 5 (R2).
    #[serde(default)]
    pub cfop_interno: Option<String>,
    /// CFOP para fora de SP, começa com 6 (R2).
    #[serde(default)]
    pub cfop_interestadual: Option<String>,
    /// CSOSN, quando o emitente não é do Regime Normal (R3).
    #[serde(default)]
    pub csosn: Option<String>,
    /// CST do ICMS, quando o emitente é do Regime Normal (R4).
    #[serde(default)]
    pub cst_icms: Option<String>,
    /// Alíquota interna do ICMS (%), conforme o CST (R4).
    #[serde(default)]
    pub aliquota_icms: Option<String>,
    /// Redução da base (`pRedBC`, %), conforme o CST (R4).
    #[serde(default)]
    pub reducao_base: Option<String>,
    /// Percentual diferido (`pDif`, %), conforme o CST (R4).
    #[serde(default)]
    pub percentual_diferido: Option<String>,
    /// `cBenef` (R5).
    #[serde(default)]
    pub c_benef: Option<String>,
    /// CST do IBS/CBS (R6).
    #[serde(default)]
    pub cst_ibs_cbs: Option<String>,
    /// `cClassTrib` (R6).
    #[serde(default)]
    pub c_class_trib: Option<String>,
    /// Redução da alíquota do IBS/CBS (`pRedAliq`, %), com o CST 200 (R6).
    #[serde(default)]
    pub reducao_aliquota_ibs_cbs: Option<String>,
    /// Texto padrão do `infAdProd` (spec 0018, R1), como a pessoa digitou: o cadastro normaliza.
    #[serde(default)]
    pub informacoes_adicionais: Option<String>,
}

/// Campos dos erros da tributação (a interface põe a mensagem junto deles).
pub mod campos {
    pub const CFOP_INTERNO: &str = "CFOP dentro de SP";
    pub const CFOP_INTERESTADUAL: &str = "CFOP para fora de SP";
    pub const ALIQUOTA_ICMS: &str = "alíquota interna do ICMS";
    pub const REDUCAO_BASE: &str = "redução da base";
    pub const PERCENTUAL_DIFERIDO: &str = "percentual diferido";
    pub const REDUCAO_ALIQUOTA_IBS_CBS: &str = "redução da alíquota do IBS/CBS";
    /// Prefixo dos erros do texto padrão (spec 0018, R1).
    pub const INFORMACOES_ADICIONAIS: &str = "informacoesAdicionais";
}

/// ICMS do Regime Normal do produto (spec 0013, R4): só os percentuais que o CST usa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IcmsNormal {
    pub cst: CstIcms,
    /// Alíquota interna, em décimos de milésimo de ponto percentual (18% = 180000).
    pub p_icms_e4: Option<u32>,
    pub p_red_bc_e4: Option<u32>,
    pub p_dif_e4: Option<u32>,
}

/// O grupo de ICMS que o formulário do produto grava: o do CRT do emitente (spec 0013, R3, R4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IcmsDoRegime {
    Simples(Csosn),
    Normal(IcmsNormal),
}

/// Tributação gravada no produto (spec 0013). O produto guarda os grupos de ICMS dos dois regimes:
/// trocar o CRT do emitente não altera os produtos (R8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TributacaoProduto {
    pub origem: Origem,
    pub cfop_interno: Cfop,
    pub cfop_interestadual: Cfop,
    pub csosn: Option<Csosn>,
    pub icms_normal: Option<IcmsNormal>,
    pub c_benef: Option<CodigoBeneficio>,
    pub cst_ibs_cbs: CstIbsCbs,
    pub c_class_trib: ClassTrib,
    /// `pRedAliq`, só com o CST 200.
    pub p_red_aliq_e4: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NovoProduto {
    pub codigo: String,
    pub descricao: String,
    pub ncm: Ncm,
    pub unidade: String,
    pub preco_e4: u64,
    pub atividade_simples: AtividadeSimples,
    pub origem: Origem,
    pub cfop_interno: Cfop,
    pub cfop_interestadual: Cfop,
    pub icms: IcmsDoRegime,
    pub c_benef: Option<CodigoBeneficio>,
    pub cst_ibs_cbs: CstIbsCbs,
    pub c_class_trib: ClassTrib,
    pub p_red_aliq_e4: Option<u32>,
    /// Texto padrão normalizado; `None` sem texto.
    pub informacoes_adicionais: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Produto {
    pub id: i64,
    pub empresa_id: i64,
    pub codigo: String,
    pub descricao: String,
    pub ncm: Ncm,
    pub unidade: String,
    /// Preço unitário em décimos de milésimo.
    pub preco_e4: u64,
    pub ativo: bool,
    /// `cAtivSN` do item (spec 0012, R3).
    pub atividade_simples: AtividadeSimples,
    /// Tributação do produto (spec 0013).
    pub tributacao: TributacaoProduto,
    /// Texto padrão do `infAdProd` (spec 0018, R1), já normalizado; `None` sem texto.
    pub informacoes_adicionais: Option<String>,
}

/// Texto do campo: ausente vira o padrão; presente (mesmo vazio) é conferido.
fn ou_padrao<'a>(campo: &'a Option<String>, padrao: &'a str) -> &'a str {
    campo.as_deref().unwrap_or(padrao)
}

/// Percentual de 0 a 100 conforme a exigência do CST: o que o CST não usa não é gravado (R4).
fn percentual(campo: &'static str, entrada: Option<&str>, exigencia: Exigencia) -> Result<Option<u32>, ErroCadastro> {
    match exigencia {
        Exigencia::NaoUsa => Ok(None),
        Exigencia::Opcional => aliquota_e4_opcional(campo, entrada.unwrap_or("")),
        Exigencia::Obrigatorio => aliquota_e4_opcional(campo, entrada.unwrap_or(""))?
            .map(Some)
            .ok_or_else(|| erro(campo, "obrigatório com este CST")),
    }
}

fn icms_normal(f: &FormularioProduto) -> Result<IcmsNormal, ErroCadastro> {
    let cst: CstIcms = match f.cst_icms.as_deref().map(str::trim) {
        None | Some("") => return Err(erro(CstIcms::CAMPO, "obrigatório no Regime Normal")),
        Some(c) => c.parse()?,
    };
    Ok(IcmsNormal {
        cst,
        p_icms_e4: percentual(campos::ALIQUOTA_ICMS, f.aliquota_icms.as_deref(), cst.aliquota())?,
        p_red_bc_e4: percentual(campos::REDUCAO_BASE, f.reducao_base.as_deref(), cst.reducao())?,
        p_dif_e4: percentual(
            campos::PERCENTUAL_DIFERIDO,
            f.percentual_diferido.as_deref(),
            cst.diferimento(),
        )?,
    })
}

impl NovoProduto {
    /// Confere o formulário com a tributação do `crt` do emitente: CSOSN no Simples (CRT 1, 2 e 4),
    /// CST do ICMS e os campos que ele pede no Regime Normal (spec 0013, R3, R4).
    pub fn de_formulario(f: FormularioProduto, crt: Crt) -> Result<Self, ErroCadastro> {
        let icms = match crt {
            Crt::RegimeNormal => IcmsDoRegime::Normal(icms_normal(&f)?),
            Crt::SimplesNacional | Crt::SimplesExcessoSublimite | Crt::Mei => {
                IcmsDoRegime::Simples(ou_padrao(&f.csosn, Csosn::SemCredito.codigo()).parse()?)
            }
        };
        let c_benef = CodigoBeneficio::opcional(f.c_benef.as_deref())?;
        if let IcmsDoRegime::Normal(n) = &icms
            && n.cst.exige_cbenef()
            && c_benef.is_none()
        {
            return Err(erro(
                CodigoBeneficio::CAMPO,
                format!(
                    "obrigatório com o CST {} (use SEM CBENEF quando não houver benefício)",
                    n.cst.codigo()
                ),
            ));
        }
        let cst_ibs_cbs: CstIbsCbs = ou_padrao(&f.cst_ibs_cbs, CstIbsCbs::Integral.codigo()).parse()?;
        let c_class_trib = ClassTrib::parse(ou_padrao(&f.c_class_trib, "000001"), cst_ibs_cbs)?;
        let p_red_aliq_e4 = if cst_ibs_cbs.exige_reducao() {
            Some(reducao_e4(
                campos::REDUCAO_ALIQUOTA_IBS_CBS,
                f.reducao_aliquota_ibs_cbs.as_deref().unwrap_or(""),
            )?)
        } else {
            None
        };
        let informacoes_adicionais = texto_livre(f.informacoes_adicionais.as_deref().unwrap_or(""), MAX_INF_AD_PROD)
            .map_err(|e| erro(campos::INFORMACOES_ADICIONAIS, e.to_string()))?;
        Ok(Self {
            informacoes_adicionais,
            origem: ou_padrao(&f.origem, Origem::Nacional.codigo()).parse()?,
            cfop_interno: Cfop::parse(campos::CFOP_INTERNO, ou_padrao(&f.cfop_interno, "5102"), '5')?,
            cfop_interestadual: Cfop::parse(
                campos::CFOP_INTERESTADUAL,
                ou_padrao(&f.cfop_interestadual, "6102"),
                '6',
            )?,
            icms,
            c_benef,
            cst_ibs_cbs,
            c_class_trib,
            p_red_aliq_e4,
            // `cProd` (1 a 60), `xProd` (1 a 120), `uCom` (1 a 6).
            codigo: texto_ate("código", &f.codigo, 1, 60)?,
            descricao: texto_ate("descrição", &f.descricao, 1, 120)?,
            ncm: Ncm::parse(&f.ncm)?,
            unidade: texto_ate("unidade", &f.unidade, 1, 6)?,
            preco_e4: decimal_e4("preço unitário", &f.preco, 4)?,
            atividade_simples: match f.atividade_simples {
                None => AtividadeSimples::default(),
                Some(codigo) => codigo.parse()?,
            },
        })
    }
}

const SELECT: &str = "SELECT id, empresa_id, codigo, descricao, ncm, unidade, preco_e4, ativo, c_ativ_sn, orig,
    cfop_interno, cfop_interestadual, csosn, cst_icms, p_icms_e4, p_red_bc_e4, p_dif_e4, c_benef, cst_ibs_cbs,
    c_class_trib, p_red_aliq_e4, informacoes_adicionais FROM produto";

/// Percentual gravado (`INTEGER` de 0 a 1.000.000, pelo CHECK).
fn percentual_de(r: &SqliteRow, coluna: usize, campo: &str) -> Resultado<Option<u32>> {
    r.get::<Option<i64>, _>(coluna)
        .map(|v| u32::try_from(v).map_err(|e| invalido(campo, e)))
        .transpose()
}

fn tributacao_de(r: &SqliteRow) -> Resultado<TributacaoProduto> {
    let texto = |coluna: usize| r.get::<String, _>(coluna);
    let cst_ibs_cbs: CstIbsCbs = texto(18).parse().map_err(|e| invalido("cst_ibs_cbs", e))?;
    let icms_normal = r
        .get::<Option<String>, _>(13)
        .map(|cst| -> Resultado<IcmsNormal> {
            Ok(IcmsNormal {
                cst: cst.parse().map_err(|e| invalido("cst_icms", e))?,
                p_icms_e4: percentual_de(r, 14, "p_icms_e4")?,
                p_red_bc_e4: percentual_de(r, 15, "p_red_bc_e4")?,
                p_dif_e4: percentual_de(r, 16, "p_dif_e4")?,
            })
        })
        .transpose()?;
    Ok(TributacaoProduto {
        origem: r
            .get::<i64, _>(9)
            .to_string()
            .parse()
            .map_err(|e| invalido("orig", e))?,
        cfop_interno: Cfop::parse("cfop_interno", &texto(10), '5').map_err(|e| invalido("cfop_interno", e))?,
        cfop_interestadual: Cfop::parse("cfop_interestadual", &texto(11), '6')
            .map_err(|e| invalido("cfop_interestadual", e))?,
        csosn: r
            .get::<Option<String>, _>(12)
            .map(|c| c.parse().map_err(|e| invalido("csosn", e)))
            .transpose()?,
        icms_normal,
        c_benef: r
            .get::<Option<String>, _>(17)
            .map(|c| CodigoBeneficio::parse(&c).map_err(|e| invalido("c_benef", e)))
            .transpose()?,
        cst_ibs_cbs,
        c_class_trib: ClassTrib::parse(&texto(19), cst_ibs_cbs).map_err(|e| invalido("c_class_trib", e))?,
        p_red_aliq_e4: percentual_de(r, 20, "p_red_aliq_e4")?,
    })
}

fn produto_de(r: &SqliteRow) -> Resultado<Produto> {
    Ok(Produto {
        id: r.get(0),
        empresa_id: r.get(1),
        codigo: r.get(2),
        descricao: r.get(3),
        ncm: Ncm::parse(&r.get::<String, _>(4)).map_err(|e| invalido("ncm", e))?,
        unidade: r.get(5),
        preco_e4: u64::try_from(r.get::<i64, _>(6)).map_err(|e| invalido("preço", e))?,
        ativo: r.get(7),
        atividade_simples: r.get::<String, _>(8).parse().map_err(|e| invalido("c_ativ_sn", e))?,
        tributacao: tributacao_de(r)?,
        informacoes_adicionais: r.get(21),
    })
}

async fn codigo_repetido(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
    codigo: &str,
    exceto: Option<i64>,
) -> Resultado<()> {
    let existente = sqlx::query("SELECT ativo FROM produto WHERE empresa_id = ? AND codigo = ? AND id IS NOT ?")
        .bind(empresa_id)
        .bind(codigo)
        .bind(exceto)
        .fetch_optional(&mut **tx)
        .await?;
    match existente {
        // Com o campo, para a interface marcar o código (spec 0010, R15).
        Some(r) => Err(erro(
            "código",
            format!(
                "já há um produto com o código {codigo:?} neste emitente{}",
                if r.get::<bool, _>(0) {
                    ""
                } else {
                    " (desativado: reative-o)"
                }
            ),
        )
        .into()),
        None => Ok(()),
    }
}

pub(crate) fn preco(p: u64) -> Resultado<i64> {
    i64::try_from(p).map_err(|_| ErroBanco::Regra("preço grande demais".into()))
}

/// Grava a tributação comum aos dois regimes, o grupo de ICMS do regime do formulário e o texto
/// padrão (spec 0018); o grupo do outro regime fica como está (spec 0013, R8).
async fn gravar_tributacao(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, id: i64, p: &NovoProduto) -> Resultado<()> {
    sqlx::query(
        "UPDATE produto SET orig = ?, cfop_interno = ?, cfop_interestadual = ?, c_benef = ?, cst_ibs_cbs = ?,
             c_class_trib = ?, p_red_aliq_e4 = ?, informacoes_adicionais = ?
         WHERE id = ?",
    )
    .bind(i64::from(p.origem.codigo().parse::<u8>().unwrap_or(0)))
    .bind(p.cfop_interno.as_str())
    .bind(p.cfop_interestadual.as_str())
    .bind(p.c_benef.as_ref().map(CodigoBeneficio::as_str))
    .bind(p.cst_ibs_cbs.codigo())
    .bind(p.c_class_trib.as_str())
    .bind(p.p_red_aliq_e4)
    .bind(p.informacoes_adicionais.as_deref())
    .bind(id)
    .execute(&mut **tx)
    .await?;
    match &p.icms {
        IcmsDoRegime::Simples(csosn) => {
            sqlx::query("UPDATE produto SET csosn = ? WHERE id = ?")
                .bind(csosn.codigo())
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        IcmsDoRegime::Normal(n) => {
            sqlx::query("UPDATE produto SET cst_icms = ?, p_icms_e4 = ?, p_red_bc_e4 = ?, p_dif_e4 = ? WHERE id = ?")
                .bind(n.cst.codigo())
                .bind(n.p_icms_e4)
                .bind(n.p_red_bc_e4)
                .bind(n.p_dif_e4)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

/// Cria o produto na transação, com a auditoria do cadastro. O diálogo e a importação (spec 0020,
/// R8, R9) gravam do mesmo jeito.
pub(crate) async fn inserir_produto_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
    novo: &NovoProduto,
) -> Resultado<i64> {
    codigo_repetido(tx, empresa_id, &novo.codigo, None).await?;
    let id: i64 = sqlx::query(
        "INSERT INTO produto (empresa_id, codigo, descricao, ncm, unidade, preco_e4, c_ativ_sn, criado_em,
             atualizado_em)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(empresa_id)
    .bind(&novo.codigo)
    .bind(&novo.descricao)
    .bind(novo.ncm.as_str())
    .bind(&novo.unidade)
    .bind(preco(novo.preco_e4)?)
    .bind(novo.atividade_simples.codigo())
    .bind(agora())
    .bind(agora())
    .fetch_one(&mut **tx)
    .await?
    .get(0);
    // A coluna `csosn` nasce com 102 (padrão da migração, R9); o produto novo do Regime Normal
    // não tem CSOSN.
    sqlx::query("UPDATE produto SET csosn = NULL WHERE id = ?")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    gravar_tributacao(tx, id, novo).await?;
    auditar_em(
        tx,
        "produto_cadastrado",
        empresa_id,
        &format!("produto {id} ({})", novo.codigo),
    )
    .await?;
    Ok(id)
}

/// Grava o produto `id` do emitente na transação (dados e tributação inteira), com a auditoria da
/// edição. O diálogo e a importação de empresas (spec 0021, R9) gravam do mesmo jeito.
pub(crate) async fn atualizar_produto_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    empresa_id: i64,
    dados: &NovoProduto,
) -> Resultado<()> {
    codigo_repetido(tx, empresa_id, &dados.codigo, Some(id)).await?;
    sqlx::query(
        "UPDATE produto SET codigo = ?, descricao = ?, ncm = ?, unidade = ?, preco_e4 = ?, c_ativ_sn = ?,
             atualizado_em = ?
         WHERE id = ?",
    )
    .bind(&dados.codigo)
    .bind(&dados.descricao)
    .bind(dados.ncm.as_str())
    .bind(&dados.unidade)
    .bind(preco(dados.preco_e4)?)
    .bind(dados.atividade_simples.codigo())
    .bind(agora())
    .bind(id)
    .execute(&mut **tx)
    .await?;
    gravar_tributacao(tx, id, dados).await?;
    auditar_em(
        tx,
        "produto_editado",
        empresa_id,
        &format!("produto {id} ({})", dados.codigo),
    )
    .await
}

impl Banco {
    pub async fn cadastrar_produto(&self, empresa_id: i64, novo: &NovoProduto) -> Resultado<Produto> {
        self.empresa(empresa_id).await?;
        let mut tx = self.transacao().await?;
        let id = inserir_produto_em(&mut tx, empresa_id, novo).await?;
        tx.commit().await?;
        self.produto(id).await
    }

    pub async fn produto(&self, id: i64) -> Resultado<Produto> {
        let r = sqlx::query(&format!("{SELECT} WHERE id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or(ErroBanco::NaoEncontrado("produto"))?;
        produto_de(&r)
    }

    /// Produtos do emitente por código, sem diferenciar maiúsculas; os desativados só com
    /// `incluir_desativados`.
    pub async fn produtos(&self, empresa_id: i64, incluir_desativados: bool) -> Resultado<Vec<Produto>> {
        let filtro = if incluir_desativados { "" } else { "AND ativo = 1" };
        let mut lista = sqlx::query(&format!("{SELECT} WHERE empresa_id = ? {filtro}"))
            .bind(empresa_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(produto_de)
            .collect::<Resultado<Vec<_>>>()?;
        ordenar_produtos(&mut lista);
        Ok(lista)
    }

    /// Busca da linha de item (spec 0010, R5): os ativos do emitente que casam com o termo (R2),
    /// até `limite`.
    pub async fn buscar_produtos(&self, empresa_id: i64, termo: &str, limite: usize) -> Resultado<Vec<Produto>> {
        let termo = Termo::novo(termo);
        Ok(self
            .produtos(empresa_id, false)
            .await?
            .into_iter()
            .filter(|p| termo.casa_produto(p))
            .take(limite)
            .collect())
    }

    /// Tela Produtos (spec 0010, R8): os que casam com o termo, uma página por vez.
    pub async fn listar_produtos(
        &self,
        empresa_id: i64,
        termo: &str,
        incluir_desativados: bool,
        pagina: usize,
        por_pagina: usize,
    ) -> Resultado<Pagina<Produto>> {
        let termo = Termo::novo(termo);
        let lista = self
            .produtos(empresa_id, incluir_desativados)
            .await?
            .into_iter()
            .filter(|p| termo.casa_produto(p))
            .collect();
        Ok(paginar(lista, pagina, por_pagina))
    }

    /// Produtos do emitente com estes ids, inclusive os desativados (reenvio da rejeitada, spec
    /// 0010, R7). Id de outro emitente ou inexistente fica de fora.
    pub async fn produtos_por_id(&self, empresa_id: i64, ids: &[i64]) -> Resultado<Vec<Produto>> {
        let ids: std::collections::HashSet<i64> = ids.iter().copied().collect();
        Ok(self
            .produtos(empresa_id, true)
            .await?
            .into_iter()
            .filter(|p| ids.contains(&p.id))
            .collect())
    }

    pub async fn atualizar_produto(&self, id: i64, dados: &NovoProduto) -> Resultado<Produto> {
        let atual = self.produto(id).await?;
        let mut tx = self.transacao().await?;
        atualizar_produto_em(&mut tx, id, atual.empresa_id, dados).await?;
        tx.commit().await?;
        self.produto(id).await
    }

    pub async fn desativar_produto(&self, id: i64) -> Resultado<()> {
        self.produto_ativo(id, false, "produto_desativado").await
    }

    pub async fn reativar_produto(&self, id: i64) -> Resultado<()> {
        self.produto_ativo(id, true, "produto_reativado").await
    }

    async fn produto_ativo(&self, id: i64, ativo: bool, acao: &str) -> Resultado<()> {
        let atual = self.produto(id).await?;
        let mut tx = self.transacao().await?;
        sqlx::query("UPDATE produto SET ativo = ?, atualizado_em = ? WHERE id = ?")
            .bind(ativo)
            .bind(agora())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        auditar_em(&mut tx, acao, atual.empresa_id, &format!("produto {id}")).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::str::FromStr;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    use super::*;

    static COMPLETO: Migrator = sqlx::migrate!("./migrations");

    /// Migração 0015 (spec 0018, CA7): o produto gravado na 0014 é lido por [`Banco::produto`]
    /// sem o texto padrão do `infAdProd`, com o resto como estava.
    #[tokio::test]
    async fn produto_gravado_antes_da_0015_sem_texto() {
        let opcoes = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opcoes)
            .await
            .unwrap();
        let ate_0014 = Migrator {
            migrations: Cow::Owned(COMPLETO.iter().filter(|m| m.version <= 14).cloned().collect()),
            ignore_missing: false,
            locking: COMPLETO.locking,
            no_tx: COMPLETO.no_tx,
        };
        ate_0014.run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO pessoa (id, tipo, documento, nome, atualizado_em) VALUES (1, 'cnpj', '11222333000181', 'Um', 'a')",
            "INSERT INTO empresa (id, pessoa_id, ie, crt, criado_em) VALUES (1, 1, '1', 1, 'a')",
            "INSERT INTO produto (id, empresa_id, codigo, descricao, ncm, unidade, preco_e4, criado_em, atualizado_em)
                 VALUES (1, 1, 'P1', 'Rele', '85364900', 'UN', 100000, 'a', 'a')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let banco = Banco::com_pool(pool);
        banco.preparar().await.unwrap();

        let p = banco.produto(1).await.unwrap();
        assert_eq!(p.informacoes_adicionais, None);
        assert_eq!(
            (p.codigo.as_str(), p.descricao.as_str(), p.preco_e4),
            ("P1", "Rele", 100000)
        );
    }
}
