//! Empresas emitentes. Segue `nfse-db/src/empresas.rs` do Emissor de NFS-e (ADR 0007), com os
//! campos do emitente da NF-e (IE, CRT, endereço com código IBGE) e sem exclusão: a empresa só é
//! desativada e reativada (spec 0002, R5).

use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use chrono::{DateTime, Utc};
use nfe_core::municipios::municipio_oficial;
use nfe_core::{
    Cep, Cnpj, CodigoMunicipio, Crt, ErroCadastro, InscricaoEstadual, Uf, aliquota_e4_opcional, texto_tstring_valido,
    uf_do_emitente,
};

use crate::{Banco, ErroBanco, Resultado, agora, auditar_em, data_gravada};

/// Ambiente de emissão (spec 0008): o tipo é o do `nfe-core`, guardado como texto.
pub use nfe_core::Ambiente;

/// Lê o ambiente guardado no banco.
pub(crate) fn ambiente_de(texto: &str) -> Resultado<Ambiente> {
    Ambiente::de(texto).ok_or_else(|| ErroBanco::DadoInvalido(format!("ambiente {texto:?}")))
}

/// Ambiente atual do emitente, dentro da transação.
pub(crate) async fn ambiente_do_emitente(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
) -> Resultado<Ambiente> {
    let r = sqlx::query("SELECT ambiente FROM empresa WHERE id = ?")
        .bind(empresa_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ErroBanco::NaoEncontrado("empresa"))?;
    ambiente_de(&r.get::<String, _>(0))
}

/// Endereço do emitente (`enderEmit`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Endereco {
    pub logradouro: String,
    pub numero: String,
    pub complemento: Option<String>,
    pub bairro: String,
    pub codigo_municipio: CodigoMunicipio,
    pub municipio: String,
    pub uf: Uf,
    pub cep: Cep,
}

/// O que a interface manda, em texto, antes de validar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormularioEmpresa {
    pub cnpj: String,
    pub razao_social: String,
    pub nome_fantasia: Option<String>,
    pub logradouro: String,
    pub numero: String,
    pub complemento: Option<String>,
    pub bairro: String,
    /// Só o código: o nome gravado é o oficial da tabela do IBGE (spec 0011, R4).
    pub codigo_municipio: String,
    pub uf: String,
    pub cep: String,
    pub telefone: Option<String>,
    pub email: Option<String>,
    pub ie: String,
    pub crt: u8,
    /// Alíquota efetiva do IBS no Simples (%), opcional, até 4 casas (spec 0012, R2).
    #[serde(default)]
    pub aliquota_ibs_simples: Option<String>,
    /// Alíquota efetiva da CBS no Simples (%), opcional, até 4 casas.
    #[serde(default)]
    pub aliquota_cbs_simples: Option<String>,
    /// Percentual de crédito do ICMS no Simples (`pCredSN`, %), opcional, até 4 casas (spec 0013,
    /// R15).
    #[serde(default)]
    pub credito_icms_simples: Option<String>,
    /// Emitir sem o grupo IBS/CBS durante a dispensa do Simples (spec 0015, R1); desligada no
    /// formulário antigo, sem o campo.
    #[serde(default)]
    pub dispensa_ibs_cbs_simples: bool,
}

/// Campo do `pCredSN` nos erros.
pub const CAMPO_PCREDSN: &str = "percentual de crédito do ICMS no Simples";

/// Dados de uma empresa já validados, prontos para gravar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NovaEmpresa {
    pub cnpj: Cnpj,
    pub razao_social: String,
    pub nome_fantasia: Option<String>,
    pub endereco: Endereco,
    pub telefone: Option<String>,
    pub email: Option<String>,
    pub ie: InscricaoEstadual,
    pub crt: Crt,
    /// Alíquotas efetivas do Simples, em décimos de milésimo de ponto percentual (3,25% = 32500).
    pub p_ibs_sn_e4: Option<u32>,
    pub p_cbs_sn_e4: Option<u32>,
    /// `pCredSN`, em décimos de milésimo de ponto percentual (1,25% = 12500).
    pub p_cred_sn_e4: Option<u32>,
    /// Emitir sem o grupo IBS/CBS durante a dispensa do Simples (spec 0015). Gravada como veio,
    /// mesmo com outro CRT: a emissão só a usa com CRT 1.
    pub dispensa_ibs_cbs_sn: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Empresa {
    pub id: i64,
    pub cnpj: Cnpj,
    pub razao_social: String,
    pub nome_fantasia: Option<String>,
    pub endereco: Endereco,
    pub telefone: Option<String>,
    pub email: Option<String>,
    pub ie: InscricaoEstadual,
    pub crt: Crt,
    pub ambiente: Ambiente,
    pub ativa: bool,
    /// Alíquotas efetivas do IBS e da CBS no Simples (spec 0012, R2), em décimos de milésimo de
    /// ponto percentual; vazias até a pessoa informar.
    pub p_ibs_sn_e4: Option<u32>,
    pub p_cbs_sn_e4: Option<u32>,
    /// Última mudança de qualquer uma das duas (RFC 3339 em UTC).
    pub aliquotas_sn_alteradas_em: Option<String>,
    /// Percentual de crédito do ICMS no Simples (spec 0013, R15), vazio até a pessoa informar.
    pub p_cred_sn_e4: Option<u32>,
    /// Última mudança do `pCredSN` (RFC 3339 em UTC).
    pub p_cred_sn_alterado_em: Option<String>,
    /// Emitir sem o grupo IBS/CBS durante a dispensa do Simples (spec 0015, R1).
    pub dispensa_ibs_cbs_sn: bool,
    /// Empresa importada de outra máquina que ainda não teve a numeração conferida: não emite
    /// (spec 0021, R6, R7).
    pub conferir_numeracao: bool,
}

pub(crate) fn erro(campo: &'static str, motivo: impl Into<String>) -> ErroCadastro {
    ErroCadastro {
        campo,
        motivo: motivo.into(),
    }
}

/// Texto obrigatório do leiaute (`TString`), de `min` a 60 caracteres, sem espaços nas pontas.
pub(crate) fn texto(campo: &'static str, valor: &str, min: usize) -> Result<String, ErroCadastro> {
    texto_ate(campo, valor, min, 60)
}

/// Como [`texto`], com o máximo do campo no leiaute.
pub(crate) fn texto_ate(campo: &'static str, valor: &str, min: usize, max: usize) -> Result<String, ErroCadastro> {
    let valor = valor.trim();
    let n = valor.chars().count();
    if n == 0 {
        return Err(erro(campo, "obrigatório"));
    }
    if n < min || n > max {
        return Err(erro(campo, format!("de {min} a {max} caracteres")));
    }
    if !texto_tstring_valido(valor) {
        return Err(erro(campo, "tem caractere não aceito pela NF-e"));
    }
    Ok(valor.to_owned())
}

/// Texto opcional: vazio vira `None`.
pub(crate) fn texto_opcional(campo: &'static str, valor: Option<&str>) -> Result<Option<String>, ErroCadastro> {
    match valor.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => texto(campo, v, 1).map(Some),
        None => Ok(None),
    }
}

pub(crate) fn telefone(valor: Option<&str>) -> Result<Option<String>, ErroCadastro> {
    let Some(valor) = valor.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let digitos: String = valor
        .chars()
        .filter(|c| !matches!(c, '(' | ')' | '-' | ' ' | '+'))
        .collect();
    if !(6..=14).contains(&digitos.len()) || !digitos.bytes().all(|b| b.is_ascii_digit()) {
        return Err(erro("telefone", "de 6 a 14 dígitos, com DDD"));
    }
    Ok(Some(digitos))
}

pub(crate) fn email(valor: Option<&str>) -> Result<Option<String>, ErroCadastro> {
    let Some(valor) = valor.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let valido = valor.len() <= 60
        && !valor.contains(char::is_whitespace)
        && valor
            .split_once('@')
            .is_some_and(|(usuario, dominio)| !usuario.is_empty() && dominio.contains('.') && !dominio.contains('@'));
    if !valido {
        return Err(erro("e-mail", "endereço inválido"));
    }
    Ok(Some(valor.to_owned()))
}

impl NovaEmpresa {
    /// Valida o formulário campo a campo; o erro diz qual campo e por quê.
    pub fn de_formulario(f: FormularioEmpresa) -> Result<Self, ErroCadastro> {
        let cnpj = Cnpj::parse(&f.cnpj).map_err(|e| erro("CNPJ", e.to_string()))?;
        let uf = uf_do_emitente(&f.uf)?;
        let (codigo_municipio, municipio) = municipio_oficial(&f.codigo_municipio, uf)?;
        Ok(Self {
            cnpj,
            razao_social: texto("razão social", &f.razao_social, 2)?,
            nome_fantasia: texto_opcional("nome fantasia", f.nome_fantasia.as_deref())?,
            endereco: Endereco {
                logradouro: texto("logradouro", &f.logradouro, 2)?,
                numero: texto("número", &f.numero, 1)?,
                complemento: texto_opcional("complemento", f.complemento.as_deref())?,
                bairro: texto("bairro", &f.bairro, 2)?,
                codigo_municipio,
                municipio: municipio.nome.to_owned(),
                uf,
                cep: Cep::parse(&f.cep)?,
            },
            telefone: telefone(f.telefone.as_deref())?,
            email: email(f.email.as_deref())?,
            ie: InscricaoEstadual::parse_sp(&f.ie)?,
            crt: Crt::parse(f.crt)?,
            p_ibs_sn_e4: aliquota_e4_opcional(
                "alíquota efetiva do IBS no Simples",
                f.aliquota_ibs_simples.as_deref().unwrap_or(""),
            )?,
            p_cbs_sn_e4: aliquota_e4_opcional(
                "alíquota efetiva da CBS no Simples",
                f.aliquota_cbs_simples.as_deref().unwrap_or(""),
            )?,
            p_cred_sn_e4: aliquota_e4_opcional(CAMPO_PCREDSN, f.credito_icms_simples.as_deref().unwrap_or(""))?,
            dispensa_ibs_cbs_sn: f.dispensa_ibs_cbs_simples,
        })
    }
}

const SELECT_EMPRESA: &str = "SELECT e.id, p.documento, p.nome, p.nome_fantasia, p.logradouro, p.numero,
    p.complemento, p.bairro, p.codigo_municipio, p.municipio, p.uf, p.cep, p.telefone, p.email, e.ie, e.crt,
    e.ambiente, e.ativa, e.p_ibs_sn_e4, e.p_cbs_sn_e4, e.aliquotas_sn_alteradas_em, e.p_cred_sn_e4,
    e.p_cred_sn_alterado_em, e.dispensa_ibs_cbs_sn, e.conferir_numeracao
    FROM empresa e JOIN pessoa p ON p.id = e.pessoa_id";

pub(crate) fn invalido(campo: &str, e: impl std::fmt::Display) -> ErroBanco {
    ErroBanco::DadoInvalido(format!("{campo}: {e}"))
}

/// Alíquota gravada (`INTEGER` de 0 a 1.000.000, pelo CHECK).
fn aliquota_de(r: &SqliteRow, coluna: usize, campo: &str) -> Resultado<Option<u32>> {
    r.get::<Option<i64>, _>(coluna)
        .map(|v| u32::try_from(v).map_err(|e| invalido(campo, e)))
        .transpose()
}

fn empresa_de(r: &SqliteRow) -> Resultado<Empresa> {
    let documento: String = r.get(1);
    let uf = Uf::parse(&r.get::<String, _>(10)).map_err(|e| invalido("uf", e))?;
    Ok(Empresa {
        id: r.get(0),
        cnpj: Cnpj::parse(&documento).map_err(|e| invalido("CNPJ", e))?,
        razao_social: r.get(2),
        nome_fantasia: r.get(3),
        endereco: Endereco {
            logradouro: r.get(4),
            numero: r.get(5),
            complemento: r.get(6),
            bairro: r.get(7),
            codigo_municipio: CodigoMunicipio::parse(&r.get::<String, _>(8), uf)
                .map_err(|e| invalido("município", e))?,
            municipio: r.get(9),
            uf,
            cep: Cep::parse(&r.get::<String, _>(11)).map_err(|e| invalido("cep", e))?,
        },
        telefone: r.get(12),
        email: r.get(13),
        ie: InscricaoEstadual::parse_sp(&r.get::<String, _>(14)).map_err(|e| invalido("ie", e))?,
        crt: Crt::parse(r.get(15)).map_err(|e| invalido("crt", e))?,
        ambiente: ambiente_de(&r.get::<String, _>(16))?,
        ativa: r.get(17),
        p_ibs_sn_e4: aliquota_de(r, 18, "p_ibs_sn_e4")?,
        p_cbs_sn_e4: aliquota_de(r, 19, "p_cbs_sn_e4")?,
        aliquotas_sn_alteradas_em: r.get(20),
        p_cred_sn_e4: aliquota_de(r, 21, "p_cred_sn_e4")?,
        p_cred_sn_alterado_em: r.get(22),
        dispensa_ibs_cbs_sn: r.get(23),
        conferir_numeracao: r.get(24),
    })
}

/// Grava os dados públicos da pessoa (o CNPJ não muda) e devolve o id dela.
async fn gravar_pessoa(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, nova: &NovaEmpresa) -> Resultado<i64> {
    let e = &nova.endereco;
    Ok(sqlx::query(
        "INSERT INTO pessoa (tipo, documento, nome, nome_fantasia, logradouro, numero, complemento, bairro,
             codigo_municipio, municipio, uf, cep, telefone, email, atualizado_em)
         VALUES ('cnpj', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (documento) DO UPDATE SET nome = excluded.nome, nome_fantasia = excluded.nome_fantasia,
             logradouro = excluded.logradouro, numero = excluded.numero, complemento = excluded.complemento,
             bairro = excluded.bairro, codigo_municipio = excluded.codigo_municipio, municipio = excluded.municipio,
             uf = excluded.uf, cep = excluded.cep, telefone = excluded.telefone, email = excluded.email,
             atualizado_em = excluded.atualizado_em
         RETURNING id",
    )
    .bind(nova.cnpj.as_str())
    .bind(&nova.razao_social)
    .bind(&nova.nome_fantasia)
    .bind(&e.logradouro)
    .bind(&e.numero)
    .bind(&e.complemento)
    .bind(&e.bairro)
    .bind(e.codigo_municipio.as_str())
    .bind(&e.municipio)
    .bind(e.uf.sigla())
    .bind(e.cep.as_str())
    .bind(&nova.telefone)
    .bind(&nova.email)
    .bind(agora())
    .fetch_one(&mut **tx)
    .await?
    .get(0))
}

/// Cria a empresa na transação, no `ambiente` e com as datas das alíquotas dadas. O cadastro e a
/// importação (spec 0021, R6) gravam do mesmo jeito; a auditoria fica com quem chama.
pub(crate) async fn inserir_empresa_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    nova: &NovaEmpresa,
    ambiente: Ambiente,
    aliquotas_sn_alteradas_em: Option<&str>,
    p_cred_sn_alterado_em: Option<&str>,
) -> Resultado<i64> {
    let pessoa_id = gravar_pessoa(tx, nova).await?;
    Ok(sqlx::query(
        "INSERT INTO empresa (pessoa_id, ie, crt, ambiente, criado_em, p_ibs_sn_e4, p_cbs_sn_e4,
             aliquotas_sn_alteradas_em, p_cred_sn_e4, p_cred_sn_alterado_em, dispensa_ibs_cbs_sn)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(pessoa_id)
    .bind(nova.ie.as_str())
    .bind(nova.crt.codigo())
    .bind(ambiente.texto())
    .bind(agora())
    .bind(nova.p_ibs_sn_e4)
    .bind(nova.p_cbs_sn_e4)
    .bind(aliquotas_sn_alteradas_em)
    .bind(nova.p_cred_sn_e4)
    .bind(p_cred_sn_alterado_em)
    .bind(nova.dispensa_ibs_cbs_sn)
    .fetch_one(&mut **tx)
    .await?
    .get(0))
}

/// Grava os dados cadastrais da empresa `id` na transação, com as datas das alíquotas dadas. O CNPJ
/// tem de ser o da empresa: quem chama confere. O ambiente, a numeração e a marca de conferência
/// não mudam (spec 0021, R9). A edição e a importação gravam do mesmo jeito.
pub(crate) async fn atualizar_empresa_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    dados: &NovaEmpresa,
    aliquotas_sn_alteradas_em: Option<&str>,
    p_cred_sn_alterado_em: Option<&str>,
) -> Resultado<()> {
    gravar_pessoa(tx, dados).await?;
    sqlx::query(
        "UPDATE empresa SET ie = ?, crt = ?, p_ibs_sn_e4 = ?, p_cbs_sn_e4 = ?, aliquotas_sn_alteradas_em = ?,
             p_cred_sn_e4 = ?, p_cred_sn_alterado_em = ?, dispensa_ibs_cbs_sn = ?
         WHERE id = ?",
    )
    .bind(dados.ie.as_str())
    .bind(dados.crt.codigo())
    .bind(dados.p_ibs_sn_e4)
    .bind(dados.p_cbs_sn_e4)
    .bind(aliquotas_sn_alteradas_em)
    .bind(dados.p_cred_sn_e4)
    .bind(p_cred_sn_alterado_em)
    .bind(dados.dispensa_ibs_cbs_sn)
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// O id da empresa com este CNPJ, ativa ou desativada.
pub(crate) async fn id_pelo_cnpj<'e, E>(executor: E, cnpj: &Cnpj) -> Resultado<Option<i64>>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    Ok(
        sqlx::query("SELECT e.id FROM empresa e JOIN pessoa p ON p.id = e.pessoa_id WHERE p.documento = ?")
            .bind(cnpj.as_str())
            .fetch_optional(executor)
            .await?
            .map(|r| r.get(0)),
    )
}

impl Banco {
    /// Cadastra uma empresa nova. CNPJ já cadastrado (ativo ou desativado) é recusado com o id do
    /// cadastro existente, para a interface oferecer editar ou reativar.
    pub async fn cadastrar_empresa(&self, nova: &NovaEmpresa) -> Resultado<Empresa> {
        self.cadastrar_empresa_em(nova, Utc::now()).await
    }

    /// Como [`Self::cadastrar_empresa`], com o momento que vale como a mudança das alíquotas.
    pub async fn cadastrar_empresa_em(&self, nova: &NovaEmpresa, momento: DateTime<Utc>) -> Resultado<Empresa> {
        let mut tx = self.transacao().await?;
        let existente = sqlx::query(
            "SELECT e.id, e.ativa FROM empresa e JOIN pessoa p ON p.id = e.pessoa_id WHERE p.documento = ?",
        )
        .bind(nova.cnpj.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(linha) = existente {
            return Err(ErroBanco::EmpresaJaCadastrada {
                id: linha.get(0),
                cnpj: nova.cnpj.to_string(),
                ativa: linha.get(1),
            });
        }
        let alteradas_em = (nova.p_ibs_sn_e4.is_some() || nova.p_cbs_sn_e4.is_some()).then(|| data_gravada(momento));
        let credito_em = nova.p_cred_sn_e4.is_some().then(|| data_gravada(momento));
        let id = inserir_empresa_em(
            &mut tx,
            nova,
            Ambiente::Homologacao,
            alteradas_em.as_deref(),
            credito_em.as_deref(),
        )
        .await?;
        auditar_em(&mut tx, "empresa_cadastrada", id, nova.cnpj.as_str()).await?;
        tx.commit().await?;
        self.empresa(id).await
    }

    pub async fn empresa(&self, id: i64) -> Resultado<Empresa> {
        let linha = sqlx::query(&format!("{SELECT_EMPRESA} WHERE e.id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or(ErroBanco::NaoEncontrado("empresa"))?;
        empresa_de(&linha)
    }

    /// Empresas em ordem de razão social; as desativadas só com `incluir_desativadas`.
    pub async fn empresas(&self, incluir_desativadas: bool) -> Resultado<Vec<Empresa>> {
        let filtro = if incluir_desativadas { "" } else { "WHERE e.ativa = 1" };
        sqlx::query(&format!("{SELECT_EMPRESA} {filtro} ORDER BY p.nome, e.id"))
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(empresa_de)
            .collect()
    }

    /// Atualiza os dados cadastrais. O CNPJ não muda: o certificado e as notas são dele.
    pub async fn atualizar_empresa(&self, id: i64, dados: &NovaEmpresa) -> Resultado<Empresa> {
        self.atualizar_empresa_em(id, dados, Utc::now()).await
    }

    /// Como [`Self::atualizar_empresa`]. A data da mudança das alíquotas passa a `momento` só se
    /// uma delas mudou (spec 0012, CA8); a do `pCredSN`, só se ele mudou (spec 0013, R15).
    pub async fn atualizar_empresa_em(
        &self,
        id: i64,
        dados: &NovaEmpresa,
        momento: DateTime<Utc>,
    ) -> Resultado<Empresa> {
        let atual = self.empresa(id).await?;
        if atual.cnpj != dados.cnpj {
            return Err(ErroBanco::Regra(
                "o CNPJ não pode ser alterado; cadastre a outra empresa".into(),
            ));
        }
        let aliquotas_mudaram = (atual.p_ibs_sn_e4, atual.p_cbs_sn_e4) != (dados.p_ibs_sn_e4, dados.p_cbs_sn_e4);
        let alteradas_em = if aliquotas_mudaram {
            Some(data_gravada(momento))
        } else {
            atual.aliquotas_sn_alteradas_em
        };
        let credito_mudou = atual.p_cred_sn_e4 != dados.p_cred_sn_e4;
        let credito_alterado_em = if credito_mudou {
            Some(data_gravada(momento))
        } else {
            atual.p_cred_sn_alterado_em
        };
        let mut tx = self.transacao().await?;
        atualizar_empresa_tx(
            &mut tx,
            id,
            dados,
            alteradas_em.as_deref(),
            credito_alterado_em.as_deref(),
        )
        .await?;
        let detalhe = match (aliquotas_mudaram, credito_mudou) {
            (false, false) => "dados cadastrais",
            (true, false) => "dados cadastrais e alíquotas do Simples",
            (false, true) => "dados cadastrais e crédito do ICMS no Simples",
            (true, true) => "dados cadastrais, alíquotas e crédito do ICMS no Simples",
        };
        let detalhe = match (atual.dispensa_ibs_cbs_sn, dados.dispensa_ibs_cbs_sn) {
            (false, true) => format!("{detalhe}; dispensa do IBS/CBS no Simples ligada"),
            (true, false) => format!("{detalhe}; dispensa do IBS/CBS no Simples desligada"),
            _ => detalhe.to_owned(),
        };
        auditar_em(&mut tx, "empresa_atualizada", id, &detalhe).await?;
        tx.commit().await?;
        self.empresa(id).await
    }

    /// Tira a empresa da lista de ativas; o cadastro fica no banco (nunca é apagado).
    pub async fn desativar_empresa(&self, id: i64) -> Resultado<()> {
        self.definir_ativa(id, false, "empresa_desativada").await
    }

    pub async fn reativar_empresa(&self, id: i64) -> Resultado<()> {
        self.definir_ativa(id, true, "empresa_reativada").await
    }

    async fn definir_ativa(&self, id: i64, ativa: bool, acao: &str) -> Resultado<()> {
        let mut tx = self.transacao().await?;
        let alteradas = sqlx::query("UPDATE empresa SET ativa = ? WHERE id = ?")
            .bind(ativa)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if alteradas == 0 {
            return Err(ErroBanco::NaoEncontrado("empresa"));
        }
        auditar_em(&mut tx, acao, id, "").await?;
        tx.commit().await?;
        Ok(())
    }
}
