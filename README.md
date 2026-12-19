# FCN Emissor NF-e

FCN Emissor NF-e: emissor de NF-e modelo 55 (leiaute 4.00 com IBS/CBS da reforma tributária) para pequenas empresas, escrito em Rust. Faz parte da família de emissores FCN, ao lado do FCN Emissor NFS-e.

> **Estado atual: Fase 1 — app desktop.** O app `emissor-nfe` (`just app`) emite em homologação ou, por emitente, em **Produção da SEFAZ-SP** ([spec 0008](docs/specs/0008-production-environment/spec.md)). Ele cancela, envia carta de correção e gera o DANFE da NT 2026.010. Por enquanto, só para emitente do Simples Nacional (CRT 1, CSOSN 102) em venda dentro de SP, com o IBS e a CBS de 2026 e de 2027 ([spec 0012](docs/specs/0012-ibs-cbs-2027-simples/spec.md)). A CLI `nfe-poc` (Fase 0, [spec 0001](docs/specs/0001-nfe-proof-of-concept/spec.md)) continua só em homologação. Não emite NFC-e, não atende outras UFs e não tem contingência. O que já foi entregue está nas [specs](docs/specs/README.md).

## Começando

```bash
direnv allow            # ou: devbox shell (Linux/macOS/WSL)
just setup              # git hooks e dependências
just check              # fmt-check + clippy + testes
```

### Windows sem devbox
```powershell
winget install Rustlang.Rustup Casey.Just jqlang.jq Gitleaks.Gitleaks GitHub.cli
pipx install pre-commit
```
A `nfe-poc` valida todo XML no XSD oficial com o `xmllint` antes de enviar: instale-o (por exemplo, `choco install xsltproc` ou pelo MSYS2) e deixe-o no `PATH`.

### Build de desenvolvimento do app
O `just app` (ou `cargo run -p emissor-nfe`) abre o build de debug, que nunca usa os dados do app instalado, mesmo com o mesmo `identifier`:

- pasta de dados `br.emissor-nfe.dev`, ao lado da do instalado (no Windows, `%APPDATA%\br.emissor-nfe.dev`), com banco, cofre, trava e logs próprios;
- pasta padrão das notas `Documentos\NF-e-dev`;
- título da janela terminando em "— DESENVOLVIMENTO".

É automático (`pasta_dados::DESENVOLVIMENTO`, igual a `cfg!(debug_assertions)`): não há variável nem configuração. O tamanho e a posição da janela também são próprios (`janela.json` na pasta `.dev`). Para testar com dados reais, copie **juntos** `emissor-nfe.db` (com `-wal` e `-shm`, se existirem) e `emissor-nfe.cofre` da pasta do instalado para a `.dev`, com os dois apps fechados: o banco só abre com o cofre que o acompanha.

## Crates

| Crate | Papel |
|---|---|
| `nfe-core` | tipos de domínio, CNPJ, chave de acesso |
| `nfe-cert` | certificado A1 (cópia do Emissor de NFS-e) |
| `nfe-xml` | geração dos XML, C14N, XMLDSIG, validação XSD, leitura dos retornos |
| `nfe-sefaz` | SOAP 1.2 com mTLS para os web services da SEFAZ-SP (homologação e Produção) |
| `nfe-db` | banco cifrado (SQLCipher) do app: cofre, emitentes, certificados, cadastros, notas e eventos |
| `nfe-pdf` | DANFE em PDF no leiaute do MOC e da NT 2026.010 |
| `nfe-poc` | CLI da prova de conceito (só homologação) |
| `app` (pacote `emissor-nfe`) | app desktop Tauri 2 |

Arquitetura: [docs/architecture.md](docs/architecture.md). Decisões: [docs/adr/](docs/adr/). Instalador, publicação e atualização: [docs/distribuicao.md](docs/distribuicao.md).

## Fluxo de trabalho

Desenvolvido com Claude Code em fluxo spec-driven (`/spec` → `/plan` → `/implement` → `/review` → `/ship`); detalhes em [docs/workflow.md](docs/workflow.md) e [CONTRIBUTING.md](CONTRIBUTING.md).

## Licença
[GNU AGPL-3.0-only](LICENSE) ([ADR 0003](docs/adr/0003-licenca-idioma-e-merge.md)).
