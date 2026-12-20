//! Configuração local da `nfe-poc` (`nfe-poc.toml`, fora do repositório; modelo em
//! `exemplos/nfe-poc.exemplo.toml`). Não aceita senha: campos desconhecidos são recusados (R10).

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use chrono::{DateTime, FixedOffset};
use nfe_core::{
    AtividadeSimples, Cfop, ClassTrib, Cnpj, CodigoNumerico, Cpf, Crt, Csosn, CstIbsCbs, NumeroNf, Origem, Serie, Uf,
};
use nfe_xml::nfe::{
    AliquotasIbsCbs, ClassificacaoIbsCbs, Csrt, DadosNfe, Destinatario, DocumentoDestinatario, Emitente, Endereco,
    IcmsItem, Item, ResponsavelTecnico, TributacaoIbsCbs,
};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub certificado: ConfigCertificado,
    /// Pasta onde a CLI grava os XML enviados e retornados.
    #[serde(default = "saida_padrao")]
    pub saida: PathBuf,
    /// Programa `xmllint` (do PATH, por padrão).
    #[serde(default = "xmllint_padrao")]
    pub xmllint: PathBuf,
    /// Pasta dos XSD oficiais; sem ela, a pasta `xsd/` do repositório onde a CLI foi compilada.
    #[serde(default)]
    pub xsd: Option<PathBuf>,
    pub natureza_operacao: String,
    /// `tPag` (ex.: "01" dinheiro, "17" PIX).
    #[serde(default = "pagamento_padrao")]
    pub forma_pagamento: String,
    #[serde(default)]
    pub consumidor_final: bool,
    pub emitente: ConfigEmitente,
    pub destinatario: ConfigDestinatario,
    pub item: ConfigItem,
    #[serde(default)]
    pub ibs_cbs: Option<ConfigIbsCbs>,
    pub responsavel_tecnico: ConfigResponsavelTecnico,
}

fn saida_padrao() -> PathBuf {
    PathBuf::from("saida")
}

fn xmllint_padrao() -> PathBuf {
    PathBuf::from("xmllint")
}

fn pagamento_padrao() -> String {
    "01".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigCertificado {
    /// Caminho do `.pfx` do e-CNPJ A1. A senha é pedida no terminal.
    pub pfx: PathBuf,
    /// Certificados PEM da cadeia ICP-Brasil que o Windows não tenha (servidor de homologação de SP).
    #[serde(default)]
    pub raizes_extras: Vec<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEndereco {
    pub logradouro: String,
    pub numero: String,
    #[serde(default)]
    pub complemento: Option<String>,
    pub bairro: String,
    pub codigo_municipio: String,
    pub municipio: String,
    pub uf: Uf,
    pub cep: String,
    #[serde(default)]
    pub fone: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEmitente {
    pub cnpj: Cnpj,
    pub razao_social: String,
    #[serde(default)]
    pub nome_fantasia: Option<String>,
    pub ie: String,
    pub endereco: ConfigEndereco,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigDestinatario {
    #[serde(default)]
    pub cnpj: Option<Cnpj>,
    #[serde(default)]
    pub cpf: Option<Cpf>,
    pub nome: String,
    /// 1 contribuinte, 2 isento, 9 não contribuinte.
    pub ind_ie_dest: u8,
    #[serde(default)]
    pub ie: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    pub endereco: ConfigEndereco,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigItem {
    pub codigo: String,
    pub descricao: String,
    pub ncm: String,
    pub unidade: String,
    /// Decimal com ponto, até 4 casas (ex.: "2" ou "1.5").
    pub quantidade: String,
    /// Decimal com ponto, até 2 casas (ex.: "50.00").
    pub valor_unitario: String,
}

/// Alíquotas em percentual, decimal com ponto e até 4 casas (ex.: "0.9").
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigIbsCbs {
    pub cst: String,
    pub c_class_trib: String,
    pub p_ibs_uf: String,
    pub p_ibs_mun: String,
    pub p_cbs: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigResponsavelTecnico {
    pub cnpj: Cnpj,
    pub contato: String,
    pub email: String,
    pub fone: String,
    /// Só para UFs que exigem CSRT.
    #[serde(default)]
    pub id_csrt: Option<String>,
    #[serde(default)]
    pub csrt: Option<String>,
}

/// Decimal com ponto e no máximo `casas` casas, como inteiro em 10^-casas.
pub fn decimal(texto: &str, casas: u32) -> anyhow::Result<u64> {
    let t = texto.trim();
    let (inteira, fracao) = t.split_once('.').unwrap_or((t, ""));
    if inteira.is_empty()
        || !inteira.chars().all(|c| c.is_ascii_digit())
        || !fracao.chars().all(|c| c.is_ascii_digit())
        || fracao.len() > casas as usize
    {
        bail!("{texto:?} não é um decimal com ponto e até {casas} casas");
    }
    let escala = 10u64.pow(casas);
    let fracao_escalada = format!("{fracao:0<width$}", width = casas as usize);
    let inteira: u64 = inteira.parse().context("parte inteira grande demais")?;
    let fracao: u64 = if casas == 0 { 0 } else { fracao_escalada.parse()? };
    inteira
        .checked_mul(escala)
        .and_then(|v| v.checked_add(fracao))
        .context("valor grande demais")
}

impl ConfigEndereco {
    fn endereco(&self) -> Endereco {
        Endereco {
            logradouro: self.logradouro.clone(),
            numero: self.numero.clone(),
            complemento: self.complemento.clone(),
            bairro: self.bairro.clone(),
            codigo_municipio: self.codigo_municipio.clone(),
            municipio: self.municipio.clone(),
            uf: self.uf,
            cep: self.cep.clone(),
            fone: self.fone.clone(),
        }
    }
}

impl Config {
    /// Lê o arquivo. Caminhos relativos (`saida`, `xsd`, `.pfx`, raízes extras) valem a partir da
    /// pasta do arquivo, não da pasta de onde a CLI roda: assim a checagem de número repetido olha
    /// sempre a mesma pasta de saída.
    pub fn ler(caminho: &Path) -> anyhow::Result<Self> {
        let texto = std::fs::read_to_string(caminho)
            .with_context(|| format!("não foi possível ler a configuração {}", caminho.display()))?;
        let mut c =
            Self::de_texto(&texto).with_context(|| format!("configuração inválida em {}", caminho.display()))?;
        c.resolver_caminhos(caminho.parent().unwrap_or(Path::new("")));
        Ok(c)
    }

    fn resolver_caminhos(&mut self, base: &Path) {
        let resolver = |p: &mut PathBuf| {
            if p.is_relative() {
                *p = base.join(&*p);
            }
        };
        resolver(&mut self.saida);
        resolver(&mut self.certificado.pfx);
        self.certificado.raizes_extras.iter_mut().for_each(resolver);
        if let Some(x) = self.xsd.as_mut() {
            resolver(x);
        }
    }

    pub fn de_texto(texto: &str) -> anyhow::Result<Self> {
        let c: Config = toml::from_str(texto)?;
        if c.emitente.endereco.uf != Uf::Sp {
            bail!("a Fase 0 só emite em SP (emitente em {})", c.emitente.endereco.uf);
        }
        if c.destinatario.cnpj.is_some() == c.destinatario.cpf.is_some() {
            bail!("informe exatamente um entre destinatario.cnpj e destinatario.cpf");
        }
        if c.responsavel_tecnico.id_csrt.is_some() != c.responsavel_tecnico.csrt.is_some() {
            bail!("informe responsavel_tecnico.id_csrt e responsavel_tecnico.csrt juntos");
        }
        Ok(c)
    }

    pub fn emitente(&self) -> Emitente {
        let e = &self.emitente;
        Emitente {
            cnpj: e.cnpj.clone(),
            razao_social: e.razao_social.clone(),
            nome_fantasia: e.nome_fantasia.clone(),
            endereco: e.endereco.endereco(),
            ie: e.ie.clone(),
            // A CLI continua emitindo só como Simples Nacional.
            crt: Crt::SimplesNacional,
        }
    }

    pub fn destinatario(&self) -> Destinatario {
        let d = &self.destinatario;
        let documento = match (&d.cnpj, &d.cpf) {
            (Some(c), _) => DocumentoDestinatario::Cnpj(c.clone()),
            (None, Some(c)) => DocumentoDestinatario::Cpf(c.clone()),
            (None, None) => unreachable!("validado em de_texto"),
        };
        Destinatario {
            documento,
            nome: d.nome.clone(),
            endereco: d.endereco.endereco(),
            ind_ie_dest: d.ind_ie_dest,
            ie: d.ie.clone(),
            email: d.email.clone(),
        }
    }

    pub fn item(&self) -> anyhow::Result<Item> {
        let i = &self.item;
        Ok(Item {
            codigo: i.codigo.clone(),
            descricao: i.descricao.clone(),
            ncm: i.ncm.clone(),
            unidade: i.unidade.clone(),
            quantidade_e4: decimal(&i.quantidade, 4).context("item.quantidade")?,
            // A CLI continua aceitando só 2 casas; o gerador recebe em décimos de milésimo.
            valor_unitario_e4: decimal(&i.valor_unitario, 2)
                .context("item.valor_unitario")?
                .checked_mul(100)
                .context("item.valor_unitario: valor grande demais")?,
            // Sem efeito no XML da CLI, que sai sempre com as alíquotas do ano-teste.
            atividade_simples: AtividadeSimples::Revenda,
            // A tributação de sempre da CLI: venda interna, origem 0 e CSOSN 102 (spec 0013).
            cfop: Cfop::parse("CFOP", "5102", '5')?,
            origem: Origem::Nacional,
            c_benef: None,
            icms: IcmsItem::Simples(Csosn::SemCredito),
            ibs_cbs: self.classificacao_ibs_cbs()?,
            // A CLI não escreve `infAdProd` (spec 0018, fora de escopo).
            informacoes_adicionais: None,
        })
    }

    /// CST e `cClassTrib` do `[ibs_cbs]` (sem ele, a tributação integral), agora no item.
    pub fn classificacao_ibs_cbs(&self) -> anyhow::Result<ClassificacaoIbsCbs> {
        let Some(c) = &self.ibs_cbs else {
            return Ok(ClassificacaoIbsCbs::integral());
        };
        let cst: CstIbsCbs = c.cst.parse().context("ibs_cbs.cst")?;
        Ok(ClassificacaoIbsCbs {
            cst,
            c_class_trib: ClassTrib::parse(&c.c_class_trib, cst).context("ibs_cbs.c_class_trib")?,
            p_red_aliq_e4: None,
        })
    }

    pub fn ibs_cbs(&self) -> anyhow::Result<AliquotasIbsCbs> {
        let Some(c) = &self.ibs_cbs else {
            return Ok(AliquotasIbsCbs::ano_teste_2026());
        };
        let pct = |v: &str, campo: &str| -> anyhow::Result<u32> {
            Ok(u32::try_from(
                decimal(v, 4).with_context(|| format!("ibs_cbs.{campo}"))?,
            )?)
        };
        Ok(AliquotasIbsCbs {
            p_ibs_uf_e4: pct(&c.p_ibs_uf, "p_ibs_uf")?,
            p_ibs_mun_e4: pct(&c.p_ibs_mun, "p_ibs_mun")?,
            p_cbs_e4: pct(&c.p_cbs, "p_cbs")?,
        })
    }

    /// Dados completos da NF-e para a série e o número pedidos.
    pub fn dados_nfe(
        &self,
        serie: Serie,
        numero: NumeroNf,
        cnf: CodigoNumerico,
        emissao: DateTime<FixedOffset>,
    ) -> anyhow::Result<DadosNfe> {
        Ok(DadosNfe {
            ambiente: nfe_core::Ambiente::Homologacao,
            emitente: self.emitente(),
            destinatario: self.destinatario(),
            itens: vec![self.item()?],
            tributacao: TributacaoIbsCbs::AnoTeste2026(self.ibs_cbs()?),
            responsavel_tecnico: self.responsavel_tecnico(),
            natureza_operacao: self.natureza_operacao.clone(),
            serie,
            numero,
            cnf,
            emissao,
            forma_pagamento: self.forma_pagamento.clone(),
            consumidor_final: self.consumidor_final,
            versao_aplicativo: concat!("nfe-poc ", env!("CARGO_PKG_VERSION")).to_string(),
            p_cred_sn_e4: None,
            // A CLI continua só com a parte automática do `infCpl` (spec 0014).
            informacoes_complementares: None,
        })
    }

    pub fn responsavel_tecnico(&self) -> ResponsavelTecnico {
        let r = &self.responsavel_tecnico;
        ResponsavelTecnico {
            cnpj: r.cnpj.clone(),
            contato: r.contato.clone(),
            email: r.email.clone(),
            fone: r.fone.clone(),
            csrt: match (&r.id_csrt, &r.csrt) {
                (Some(id), Some(csrt)) => Some(Csrt {
                    id: id.clone(),
                    csrt: csrt.clone(),
                }),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const EXEMPLO: &str = include_str!("../../../exemplos/nfe-poc.exemplo.toml");

    #[test]
    fn exemplo_versionado_e_valido() {
        let c = Config::de_texto(EXEMPLO).unwrap();
        assert_eq!(c.emitente.endereco.uf, Uf::Sp);
        assert_eq!(c.item().unwrap().valor_unitario_e4, 500_000);
        assert_eq!(c.ibs_cbs().unwrap().p_cbs_e4, 9_000);
    }

    #[test]
    fn caminhos_relativos_valem_a_partir_da_pasta_do_arquivo() {
        let pasta = std::env::temp_dir().join(format!("nfe-poc-config-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("config.toml");
        // O `C:/...` do exemplo só é absoluto no Windows: o teste usa um absoluto da plataforma,
        // numa string literal do TOML (sem escape das barras invertidas).
        let absoluto = std::env::temp_dir().join("fora").join("e-cnpj-a1.pfx");
        let texto = EXEMPLO
            .replacen("xmllint = ", "xsd = \"meus-xsd\"\nxmllint = ", 1)
            .replace(
                "\"C:/caminho/para/e-cnpj-a1.pfx\"",
                &format!("'{}'", absoluto.display()),
            );
        std::fs::write(&arquivo, texto).unwrap();
        let c = Config::ler(&arquivo).unwrap();
        assert_eq!(c.saida, pasta.join("saida"));
        assert_eq!(c.xsd.unwrap(), pasta.join("meus-xsd"));
        // Caminho absoluto fica como está.
        assert_eq!(c.certificado.pfx, absoluto);
        assert_eq!(c.xmllint, PathBuf::from("xmllint"));
        std::fs::remove_dir_all(&pasta).unwrap();
    }

    #[test]
    fn recusa_senha_na_configuracao() {
        let com_senha = EXEMPLO.replace("[certificado]\n", "[certificado]\nsenha = \"x\"\n");
        let erro = Config::de_texto(&com_senha).unwrap_err();
        assert!(format!("{erro:#}").contains("unknown field `senha`"), "{erro:#}");
    }

    #[test]
    fn decimais() {
        assert_eq!(decimal("50", 2).unwrap(), 5_000);
        assert_eq!(decimal("1.5", 4).unwrap(), 15_000);
        assert_eq!(decimal("0.9", 4).unwrap(), 9_000);
        assert!(decimal("1,5", 4).is_err());
        assert!(decimal("1.12345", 4).is_err());
        assert!(decimal("-1", 2).is_err());
        assert!(decimal("", 2).is_err());
    }
}
