# Architecture Decision Records

Decisões difíceis de reverter, com contexto e alternativas. Crie com `/adr`. Modelo: [0000-template.md](0000-template.md).

| Nº | Decisão | Status |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Registrar decisões arquiteturais com ADRs | aceito |
| [0002](0002-ai-development-foundation.md) | Fundação para desenvolvimento assistido por IA | aceito (itens Git, Idioma e Público substituídos por 0003) |
| [0003](0003-licenca-idioma-e-merge.md) | Licença AGPL-3.0-only, pt-BR no código e merge por rebase | aceito |
| [0004](0004-repositorio-separado-com-crates-copiados.md) | Repositório separado com crates copiados do Emissor de NFS-e | aceito |
| [0005](0005-idempotencia-pela-chave-de-acesso.md) | Idempotência da emissão pela chave de acesso | aceito |
| [0006](0006-duplicidade-539-e-denegacao.md) | Duplicidade 539, retorno ilegível e denegação na emissão | aceito |
| [0007](0007-copy-db-vault-and-app-from-nfse.md) | Banco, cofre e app desktop copiados do Emissor de NFS-e | aceito |
| [0008](0008-embedded-icp-brasil-roots.md) | ACs raiz ICP-Brasil embutidas para validar o servidor da SEFAZ | aceito |
| [0009](0009-notes-in-db-and-app-idempotency.md) | Notas no banco e idempotência da emissão no app | aceito |
| [0010](0010-cancellation-table-and-derived-status.md) | Cancelamento em tabela própria e situação "cancelada" derivada | aceito |
| [0011](0011-production-environment-and-numbering.md) | Ambiente por emitente, numeração por ambiente e recriação de `nota` | aceito |
| [0012](0012-notes-folder-layout.md) | Pasta das notas: caminho, nomes dos arquivos e o que nunca é sobrescrito | aceito |
| [0013](0013-taxation-on-the-product.md) | Tributação no produto em vez de perfis de tributação | proposto |
| [0014](0014-installer-bundled-xmllint-and-updater-key.md) | xmllint embutido no instalador do Windows e chave própria do atualizador | aceito |
| [0015](0015-company-export-format-and-numbering-check.md) | Formato `.nfeemp` e conferência da numeração pelo operador | aceito |
