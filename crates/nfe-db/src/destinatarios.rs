//! Destinatários por emitente (spec 0003, R3): CPF ou CNPJ conferidos, `indIEDest` com a IE de
//! SP, endereço só em SP. Nunca são apagados; o mesmo documento não se repete no emitente.

use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use nfe_core::municipios::municipio_oficial;
use nfe_core::{Cep, CodigoMunicipio, DocumentoPessoa, ErroCadastro, InscricaoEstadual, Uf, ie_do_destinatario};

use crate::busca::{Pagina, Termo, ordenar_destinatarios, paginar};
use crate::empresas::{Endereco, email, erro, invalido, telefone, texto, texto_opcional};
use crate::{Banco, ErroBanco, Resultado, agora, auditar_em};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormularioDestinatario {
    pub documento: String,
    pub nome: String,
    pub ind_ie_dest: u8,
    pub ie: Option<String>,
    pub email: Option<String>,
    pub telefone: Option<String>,
    pub logradouro: String,
    pub numero: String,
    pub complemento: Option<String>,
    pub bairro: String,
    /// Só o código: o nome gravado é o oficial da tabela do IBGE (spec 0011, R4).
    pub codigo_municipio: String,
    pub uf: String,
    pub cep: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NovoDestinatario {
    pub documento: DocumentoPessoa,
    pub nome: String,
    pub ind_ie_dest: u8,
    pub ie: Option<InscricaoEstadual>,
    pub email: Option<String>,
    pub telefone: Option<String>,
    pub endereco: Endereco,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Destinatario {
    pub id: i64,
    pub empresa_id: i64,
    /// `"cnpj"` ou `"cpf"`.
    pub tipo: String,
    /// Sem máscara.
    pub documento: String,
    pub nome: String,
    pub ind_ie_dest: u8,
    pub ie: Option<InscricaoEstadual>,
    pub email: Option<String>,
    pub telefone: Option<String>,
    pub endereco: Endereco,
    pub ativo: bool,
}

impl Destinatario {
    pub fn documento(&self) -> Resultado<DocumentoPessoa> {
        DocumentoPessoa::parse(&self.documento).map_err(|e| invalido("documento do destinatário", e))
    }
}

/// UF do destinatário: qualquer uma das 27 (spec 0013, R10); fora de SP, a venda é interestadual.
fn uf_do_destinatario(sigla: &str) -> Result<Uf, ErroCadastro> {
    Uf::parse(sigla).map_err(|_| erro("UF", format!("{sigla:?} não é uma UF")))
}

impl NovoDestinatario {
    pub fn de_formulario(f: FormularioDestinatario) -> Result<Self, ErroCadastro> {
        let documento = DocumentoPessoa::parse(&f.documento)?;
        let uf = uf_do_destinatario(&f.uf)?;
        let (codigo_municipio, municipio) = municipio_oficial(&f.codigo_municipio, uf)?;
        Ok(Self {
            documento,
            nome: texto("nome", &f.nome, 2)?,
            ind_ie_dest: f.ind_ie_dest,
            ie: ie_do_destinatario(f.ind_ie_dest, f.ie.as_deref(), uf)?,
            email: email(f.email.as_deref())?,
            telefone: telefone(f.telefone.as_deref())?,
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
        })
    }
}

const SELECT: &str = "SELECT id, empresa_id, tipo, documento, nome, ind_ie_dest, ie, email, telefone, logradouro,
    numero, complemento, bairro, codigo_municipio, municipio, uf, cep, ativo FROM destinatario";

fn destinatario_de(r: &SqliteRow) -> Resultado<Destinatario> {
    let uf = Uf::parse(&r.get::<String, _>(15)).map_err(|e| invalido("uf", e))?;
    let ie: Option<String> = r.get(6);
    Ok(Destinatario {
        id: r.get(0),
        empresa_id: r.get(1),
        tipo: r.get(2),
        documento: r.get(3),
        nome: r.get(4),
        ind_ie_dest: r.get(5),
        ie: ie
            .map(|ie| InscricaoEstadual::parse(&ie, uf))
            .transpose()
            .map_err(|e| invalido("ie", e))?,
        email: r.get(7),
        telefone: r.get(8),
        endereco: Endereco {
            logradouro: r.get(9),
            numero: r.get(10),
            complemento: r.get(11),
            bairro: r.get(12),
            codigo_municipio: CodigoMunicipio::parse(&r.get::<String, _>(13), uf)
                .map_err(|e| invalido("município", e))?,
            municipio: r.get(14),
            uf,
            cep: Cep::parse(&r.get::<String, _>(16)).map_err(|e| invalido("cep", e))?,
        },
        ativo: r.get(17),
    })
}

/// Documento já cadastrado no emitente (com outro id, na edição).
async fn duplicado(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
    documento: &str,
    exceto: Option<i64>,
) -> Resultado<()> {
    let existente =
        sqlx::query("SELECT id, ativo FROM destinatario WHERE empresa_id = ? AND documento = ? AND id IS NOT ?")
            .bind(empresa_id)
            .bind(documento)
            .bind(exceto)
            .fetch_optional(&mut **tx)
            .await?;
    match existente {
        // Com o campo, para a interface marcar o CPF/CNPJ (spec 0010, R15).
        Some(r) => Err(erro(
            "CPF/CNPJ",
            format!(
                "já há um destinatário com este documento neste emitente{}",
                if r.get::<bool, _>(1) {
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

/// Cria o destinatário na transação, com a auditoria do cadastro. O diálogo e a importação de
/// empresas (spec 0021, R6) gravam do mesmo jeito.
pub(crate) async fn inserir_destinatario_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    empresa_id: i64,
    novo: &NovoDestinatario,
) -> Resultado<i64> {
    duplicado(tx, empresa_id, novo.documento.as_str(), None).await?;
    let e = &novo.endereco;
    let id: i64 = sqlx::query(
        "INSERT INTO destinatario (empresa_id, tipo, documento, nome, ind_ie_dest, ie, email, telefone,
             logradouro, numero, complemento, bairro, codigo_municipio, municipio, uf, cep, criado_em,
             atualizado_em)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(empresa_id)
    .bind(novo.documento.tipo())
    .bind(novo.documento.as_str())
    .bind(&novo.nome)
    .bind(novo.ind_ie_dest)
    .bind(novo.ie.as_ref().map(InscricaoEstadual::as_str))
    .bind(&novo.email)
    .bind(&novo.telefone)
    .bind(&e.logradouro)
    .bind(&e.numero)
    .bind(&e.complemento)
    .bind(&e.bairro)
    .bind(e.codigo_municipio.as_str())
    .bind(&e.municipio)
    .bind(e.uf.sigla())
    .bind(e.cep.as_str())
    .bind(agora())
    .bind(agora())
    .fetch_one(&mut **tx)
    .await?
    .get(0);
    auditar_em(tx, "destinatario_cadastrado", empresa_id, &format!("destinatário {id}")).await?;
    Ok(id)
}

/// Grava o destinatário `id` do emitente na transação, com a auditoria da edição. O diálogo e a
/// importação de empresas (spec 0021, R9) gravam do mesmo jeito.
pub(crate) async fn atualizar_destinatario_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    empresa_id: i64,
    dados: &NovoDestinatario,
) -> Resultado<()> {
    duplicado(tx, empresa_id, dados.documento.as_str(), Some(id)).await?;
    let e = &dados.endereco;
    sqlx::query(
        "UPDATE destinatario SET tipo = ?, documento = ?, nome = ?, ind_ie_dest = ?, ie = ?, email = ?,
             telefone = ?, logradouro = ?, numero = ?, complemento = ?, bairro = ?, codigo_municipio = ?,
             municipio = ?, uf = ?, cep = ?, atualizado_em = ?
         WHERE id = ?",
    )
    .bind(dados.documento.tipo())
    .bind(dados.documento.as_str())
    .bind(&dados.nome)
    .bind(dados.ind_ie_dest)
    .bind(dados.ie.as_ref().map(InscricaoEstadual::as_str))
    .bind(&dados.email)
    .bind(&dados.telefone)
    .bind(&e.logradouro)
    .bind(&e.numero)
    .bind(&e.complemento)
    .bind(&e.bairro)
    .bind(e.codigo_municipio.as_str())
    .bind(&e.municipio)
    .bind(e.uf.sigla())
    .bind(e.cep.as_str())
    .bind(agora())
    .bind(id)
    .execute(&mut **tx)
    .await?;
    auditar_em(tx, "destinatario_editado", empresa_id, &format!("destinatário {id}")).await
}

impl Banco {
    pub async fn cadastrar_destinatario(&self, empresa_id: i64, novo: &NovoDestinatario) -> Resultado<Destinatario> {
        self.empresa(empresa_id).await?;
        let mut tx = self.transacao().await?;
        let id = inserir_destinatario_em(&mut tx, empresa_id, novo).await?;
        tx.commit().await?;
        self.destinatario(id).await
    }

    pub async fn destinatario(&self, id: i64) -> Resultado<Destinatario> {
        let r = sqlx::query(&format!("{SELECT} WHERE id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?
            .ok_or(ErroBanco::NaoEncontrado("destinatário"))?;
        destinatario_de(&r)
    }

    /// Destinatários do emitente por nome, sem acento e sem diferenciar maiúsculas; os desativados
    /// só com `incluir_desativados`.
    pub async fn destinatarios(&self, empresa_id: i64, incluir_desativados: bool) -> Resultado<Vec<Destinatario>> {
        let filtro = if incluir_desativados { "" } else { "AND ativo = 1" };
        let mut lista = sqlx::query(&format!("{SELECT} WHERE empresa_id = ? {filtro}"))
            .bind(empresa_id)
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(destinatario_de)
            .collect::<Resultado<Vec<_>>>()?;
        ordenar_destinatarios(&mut lista);
        Ok(lista)
    }

    /// Busca da emissão (spec 0010, R3): os ativos do emitente que casam com o termo (R1), até
    /// `limite`.
    pub async fn buscar_destinatarios(
        &self,
        empresa_id: i64,
        termo: &str,
        limite: usize,
    ) -> Resultado<Vec<Destinatario>> {
        let termo = Termo::novo(termo);
        Ok(self
            .destinatarios(empresa_id, false)
            .await?
            .into_iter()
            .filter(|d| termo.casa_destinatario(d))
            .take(limite)
            .collect())
    }

    /// Tela Destinatários (spec 0010, R8): os que casam com o termo, uma página por vez.
    pub async fn listar_destinatarios(
        &self,
        empresa_id: i64,
        termo: &str,
        incluir_desativados: bool,
        pagina: usize,
        por_pagina: usize,
    ) -> Resultado<Pagina<Destinatario>> {
        let termo = Termo::novo(termo);
        let lista = self
            .destinatarios(empresa_id, incluir_desativados)
            .await?
            .into_iter()
            .filter(|d| termo.casa_destinatario(d))
            .collect();
        Ok(paginar(lista, pagina, por_pagina))
    }

    pub async fn atualizar_destinatario(&self, id: i64, dados: &NovoDestinatario) -> Resultado<Destinatario> {
        let atual = self.destinatario(id).await?;
        let mut tx = self.transacao().await?;
        atualizar_destinatario_em(&mut tx, id, atual.empresa_id, dados).await?;
        tx.commit().await?;
        self.destinatario(id).await
    }

    pub async fn desativar_destinatario(&self, id: i64) -> Resultado<()> {
        self.destinatario_ativo(id, false, "destinatario_desativado").await
    }

    pub async fn reativar_destinatario(&self, id: i64) -> Resultado<()> {
        self.destinatario_ativo(id, true, "destinatario_reativado").await
    }

    async fn destinatario_ativo(&self, id: i64, ativo: bool, acao: &str) -> Resultado<()> {
        let atual = self.destinatario(id).await?;
        let mut tx = self.transacao().await?;
        sqlx::query("UPDATE destinatario SET ativo = ?, atualizado_em = ? WHERE id = ?")
            .bind(ativo)
            .bind(agora())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        auditar_em(&mut tx, acao, atual.empresa_id, &format!("destinatário {id}")).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::empresas::{FormularioEmpresa, NovaEmpresa};

    fn formulario() -> FormularioDestinatario {
        FormularioDestinatario {
            documento: "529.982.247-25".into(),
            nome: "Maria".into(),
            ind_ie_dest: 9,
            logradouro: "Rua A".into(),
            numero: "1".into(),
            bairro: "Centro".into(),
            codigo_municipio: "3550308".into(),
            uf: "SP".into(),
            cep: "01310100".into(),
            ..Default::default()
        }
    }

    /// Spec 0011, CA6: o destinatário gravado antes da tabela fica com o nome que tem até ser
    /// editado e salvo; aí passa ao nome oficial.
    #[tokio::test]
    async fn nome_antigo_fica_ate_editar() {
        let banco = Banco::em_memoria().await.unwrap();
        let empresa = NovaEmpresa::de_formulario(FormularioEmpresa {
            cnpj: "11222333000181".into(),
            razao_social: "EMPRESA TESTE LTDA".into(),
            logradouro: "Rua das Flores".into(),
            numero: "100".into(),
            bairro: "Centro".into(),
            codigo_municipio: "3550308".into(),
            uf: "SP".into(),
            cep: "01310100".into(),
            ie: "110042490114".into(),
            crt: 1,
            ..Default::default()
        })
        .unwrap();
        let emitente = banco.cadastrar_empresa(&empresa).await.unwrap().id;
        let novo = NovoDestinatario::de_formulario(formulario()).unwrap();
        let id = banco.cadastrar_destinatario(emitente, &novo).await.unwrap().id;
        sqlx::query("UPDATE destinatario SET municipio = 'S. Paulo' WHERE id = ?")
            .bind(id)
            .execute(banco.pool())
            .await
            .unwrap();

        assert_eq!(banco.destinatario(id).await.unwrap().endereco.municipio, "S. Paulo");
        let editado = banco.atualizar_destinatario(id, &novo).await.unwrap();
        assert_eq!(editado.endereco.municipio, "São Paulo");
        assert_eq!(banco.destinatario(id).await.unwrap().endereco.municipio, "São Paulo");
    }
}
