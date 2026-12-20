//! Exportação e importação de empresas entre máquinas (spec 0021; ADR 0015): o pacote de uma ou
//! mais empresas, a prévia e a gravação da importação, e a conferência da numeração.

use sqlx::Row;

use crate::pacote::{
    DestinatarioExportado, EmpresaExportada, NumeracaoExportada, Pacote, ProdutoExportado, formulario_destinatario,
    formulario_empresa, formulario_produto,
};
use crate::{Banco, ErroBanco, Resultado};

impl Banco {
    /// O pacote das empresas `ids` (R2): o emitente, a numeração gravada de cada ambiente e todos
    /// os produtos e destinatários, com os desativados. Só empresas ativas.
    pub async fn pacote_de(&self, ids: &[i64]) -> Resultado<Pacote> {
        if ids.is_empty() {
            return Err(ErroBanco::Regra("marque pelo menos uma empresa".into()));
        }
        let mut vistos = std::collections::HashSet::new();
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
            empresas.push(EmpresaExportada {
                emitente: formulario_empresa(&empresa),
                ambiente: empresa.ambiente,
                aliquotas_sn_alteradas_em: empresa.aliquotas_sn_alteradas_em.clone(),
                p_cred_sn_alterado_em: empresa.p_cred_sn_alterado_em.clone(),
                numeracoes,
                produtos,
                destinatarios,
            });
        }
        Ok(Pacote { empresas })
    }
}
