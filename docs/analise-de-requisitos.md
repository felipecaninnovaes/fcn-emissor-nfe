# Análise de requisitos — FCN Emissor NF-e (modelo 55)

Levantamento do que é preciso para construir um emissor desktop de NF-e com a mesma stack e o mesmo design do [Emissor de NFS-e](../../emissor-de-nota) (Rust + Tauri 2, design system "Emissor NFS-e"). Data: 01/12/2026. Itens marcados com **(conferir)** dependem de Nota Técnica ou legislação que muda com frequência e devem ser confirmados no [Portal Nacional da NF-e](https://www.nfe.fazenda.gov.br/portal) antes de virar spec.

> **Atualização de 01/12/2026, depois da Fase 0.** A [spec 0001](specs/0001-nfe-proof-of-concept/spec.md) foi implementada e o roteiro rodou na homologação da SEFAZ-SP: status 107, autorização 100, consulta 100, cancelamento 135. Três premissas desta análise mudaram:
> - **Inutilização:** a NT 2023.002 v1.02 (publicada em 27/10/2026) elimina os serviços de inutilização, e o Ajuste SINIEF 40/2026 já os dispensa em AC, BA e SP. A homologação de SP responde 998 (serviço desativado). O alcance por UF e as datas precisam ser conferidos na NT **(conferir)**.
> - **Autorização assíncrona:** a mesma NT elimina o envio assíncrono (`indSinc=0` passa a ser rejeitado com cStat 129). Produção está prevista para 05/04/2027; as fontes divergem sobre a data de homologação **(conferir)**. O MVP fica só com o envio síncrono.
> - **Decisões estruturais:** repositório separado com crates copiados ([ADR 0004](adr/0004-repositorio-separado-com-crates-copiados.md)), AGPL-3.0-only, pt-BR e merge por rebase ([ADR 0003](adr/0003-licenca-idioma-e-merge.md)), idempotência pela chave de acesso ([ADRs 0005](adr/0005-idempotencia-pela-chave-de-acesso.md) e [0006](adr/0006-duplicidade-539-e-denegacao.md)).
>
> Também se confirmou na Fase 0: SP autorizou em homologação **sem** CSRT, e uma venda a não contribuinte (`indIEDest=9`) exige consumidor final (`indFinal=1`, cStat 696).

---

## 1. Resumo executivo

- **O que muda de verdade em relação à NFS-e:** a NFS-e tem um único servidor nacional (REST/JSON) e um tributo principal (ISS). A NF-e tem **um autorizador por UF** (SOAP 1.2), **vários tributos por item** (ICMS, ICMS-ST, FCP, DIFAL, IPI, PIS, COFINS e, com a Reforma, IBS/CBS/IS), **cadastro de produtos** (NCM, CFOP, CEST, GTIN, origem), **contingência obrigatória** quando a SEFAZ cai e **inutilização de numeração**. A complexidade fiscal é bem maior; a de infraestrutura (cofre, certificado, assinatura, PDF, e-mail, backup) já está resolvida no projeto atual.
- **Reaproveitamento estimado:** ~50–60% da infraestrutura (certificado A1, XMLDSIG/C14N, cofre e banco cifrado, backup, e-mail, atualização, CI, interface e CSS) vem quase pronta. O núcleo fiscal (`core`, montagem do XML, cliente SEFAZ, DANFE, motor de tributação) é novo.
- **Recomendação de escopo do MVP:** NF-e modelo 55, emitente do **Simples Nacional** (CRT 1/4) e **Regime Normal sem ST própria**, operações de **venda, devolução, remessa e complementar**, internas e interestaduais, sem exportação e sem NFC-e. Contingência SVC e EPEC desde o início (é requisito, não melhoria).
- **Maior risco:** motor de tributação (CST/CSOSN × CFOP × UF × regime) e a transição IBS/CBS com Notas Técnicas mudando todo mês. Mitigação: regras tributárias são **cadastros do usuário** (perfis de tributação), não lógica embutida; o sistema valida forma e coerência, a contabilidade decide o conteúdo.

---

## 2. Base herdada do Emissor de NFS-e

### 2.1 Stack (igual)

| Camada | Tecnologia no projeto atual | Uso na NF-e |
| --- | --- | --- |
| Linguagem / build | Rust 2024 (`rust-version` 1.88), workspace `crates/*`, `just`, Devbox, pre-commit, gitleaks, cargo-deny | igual |
| App desktop | Tauri 2 (`updater`, `dialog`), MSI/DMG/AppImage, atualização pelas Releases | igual |
| Interface | HTML/CSS/JS puro, módulos ES, sem Node nem bundler ([ADR 0001](../../emissor-de-nota/docs/decisoes/0001-interface-sem-bundler.md)), IBM Plex embutida, CSP `default-src 'self'` | igual |
| Banco | SQLite + SQLCipher via `sqlx` 0.8, WAL, `synchronous = FULL`, migrações numeradas | igual, esquema novo |
| Cofre | Argon2id + AES-256-GCM, senha mestra, certificados cifrados | igual (copiar) |
| Certificado | `p12-keystore`, `x509-cert`, `rsa` (+ leitura BER própria) | igual |
| XML | `roxmltree` para ler, gerador próprio, C14N e XMLDSIG próprios conferidos contra `xmlsec1` | **mesma assinatura da NF-e** (RSA-SHA1, C14N inclusiva, enveloped) |
| Transporte | `reqwest` + `native-tls` com mTLS | igual, mas SOAP 1.2 em vez de JSON |
| PDF | `krilla` + `qrcode` | DANFE (precisa de código de barras CODE-128C) |
| E-mail | `lettre` (SMTP) + `mail-parser` | igual |
| Planilhas | `calamine`, `csv` | importação de produtos/pedidos |
| Backup na nuvem | servidor Axum + Postgres em `servidor/` | reaproveitável sem mudança de protocolo |

### 2.2 O que copiar e o que reescrever

| Crate atual | Destino na NF-e | Esforço |
| --- | --- | --- |
| `nfse-cert` | `nfe-cert` — idêntico (CNPJ do e-CNPJ, EKU, validade, assinatura RSA) | copiar |
| `nfse-xml` (c14n, assinatura) | `nfe-xml` — reaproveita C14N inclusiva + RSA-SHA1; muda o gerador (leiaute 4.00) e a leitura do `nfeProc` | médio |
| `nfse-db` (cofre, abertura, backup, nuvem, transferência) | `nfe-db` — copiar infraestrutura; tabelas fiscais novas | médio |
| `nfse-core` (CNPJ alfanumérico, CPF, valores em centavos, municípios IBGE) | `nfe-core` — copiar tipos base; acrescentar NCM, CFOP, CST/CSOSN, UF, chave de 44 dígitos, cálculo de impostos | **alto** |
| `nfse-nacional` | `nfe-sefaz` — novo: SOAP, tabela de URLs por UF/ambiente/serviço, contingência | **alto** |
| `nfse-emissor` | `nfe-emissor` — mesmo padrão (validar antes de reservar, gravar `enviando`, reconciliar), fluxos novos | alto |
| `nfse-pdf` | `nfe-pdf` — layout DANFE novo (retrato/paisagem, itens paginados, código de barras) | alto |
| `nfse-poc` | `nfe-poc` — CLI de diagnóstico (status do serviço, consulta por chave, assinar e validar) | baixo |
| `app` + `ui/` | app novo com o mesmo esqueleto (`comandos/`, `chamar`, navegação, tabela, formulários, trava) | médio |

### 2.3 Repositório separado × monorepo (decidido: opção 1, [ADR 0004](adr/0004-repositorio-separado-com-crates-copiados.md))

O repositório `emissor-de-nota-nfe` foi criado separado. Três caminhos:

1. **Repositório separado, crates copiados** (recomendado para começar): independência total; o custo é corrigir bugs de cofre/assinatura em dois lugares. Registrar em ADR.
2. **Crates comuns extraídos** (`doc-cert`, `doc-xmldsig`, `doc-cofre`) e consumidos por dependência git dos dois projetos: menos duplicação, mais atrito de versão para um mantenedor só.
3. **Monorepo / um só app** que emite NFS-e e NF-e: faz sentido se o mesmo escritório usar os dois (empresas mistas comércio + serviço). Maior acoplamento e o app atual já está em Produção.

Sugestão: começar pelo 1, com os crates copiados sem alteração de API, e decidir sobre o 2 depois do MVP.

### 2.4 Conflitos com o modelo deste repositório (resolvidos na Fase 0: [ADR 0003](adr/0003-licenca-idioma-e-merge.md), ADRs em `docs/adr/`)

O `CLAUDE.md` deste repositório ainda é o modelo (TODO de bootstrap) e diverge do projeto atual:

| Ponto | Modelo deste repo | Projeto atual | Sugestão |
| --- | --- | --- | --- |
| Idioma do código | inglês | português (identificadores, comentários, commits) | português, para os crates copiados não virarem mistura |
| Merge | squash | rebase, sem squash | o do projeto atual |
| Pasta de ADRs | `docs/adr/` | `docs/decisoes/` | escolher uma e ajustar o `CLAUDE.md` |
| Licença | MIT (cita "compatível com MIT") | AGPL-3.0 | definir antes do primeiro commit de código copiado — **código AGPL copiado obriga AGPL** |

Rodar `/bootstrap` resolvendo esses quatro pontos antes de implementar.

---

## 3. Contexto regulatório

- **Documento:** NF-e modelo 55, leiaute **4.00**, Manual de Orientação do Contribuinte (MOC) 7.0 e Notas Técnicas posteriores. Schemas no pacote de liberação (PL) vigente — versionar os XSD por pacote, como o projeto atual faz em `xsd/`.
- **Credenciamento:** o emitente precisa de Inscrição Estadual ativa e estar credenciado como emissor de NF-e na SEFAZ da UF (automático em muitas UFs, pedido em outras). Homologação não tem valor fiscal e normalmente aceita qualquer contribuinte credenciado — melhor que a Produção Restrita da NFS-e (E0084).
- **Responsável técnico (`infRespTec`):** obrigatório; algumas UFs exigem também o **CSRT** (código de segurança do responsável técnico) e o `hashCSRT`. O desenvolvedor precisa se cadastrar nas UFs que exigem. **(conferir por UF)**
- **Notas Técnicas relevantes em dez/2026 (conferir versões):**
  - **NT 2025.002 (RTC, IBS/CBS/IS)** — grupos `IBSCBS` por item e totalizadores. A rejeição por ausência do grupo (regra UB12-10) foi adiada sem data na v1.51, mas a obrigação legal (LC 214/2025) continua; a v1.53 foi aprovada em out/2026. Tratar o preenchimento como obrigatório.
  - **NT 2026.004** — CNPJ alfanumérico na NF-e/NFC-e (o `nfse-core` já trata CNPJ alfanumérico).
  - **NT 2026.010** — novo leiaute do DANFE com IBS, CBS e IS (retrato como referência, paisagem alternativo).
  - **NT 2026.002** — DANFE simplificado em operações típicas de NFC-e.
  - **NT 2026.007** — NF-e sem IE para contribuintes de IBS/CBS, só pela SVRS.
- **Prazos operacionais (conferir na UF):**
  - Cancelamento: até 24 h da autorização (cancelamento extemporâneo depende da UF).
  - Inutilização de números pulados: até o dia 10 do mês seguinte.
  - Carta de correção (CC-e): até 20 por nota, texto de 15 a 1.000 caracteres; não corrige valores, alíquotas, quantidades, dados que mudem remetente/destinatário nem data de emissão/saída. Prazo conforme legislação da UF.
  - Guarda do XML: 5 anos (prazo decadencial), emitente e destinatário.
  - Envio do XML ao destinatário e ao transportador: obrigatório.

---

## 4. Requisitos funcionais

Prioridade: **M** = MVP · **F2** = segunda fase · **F3** = depois · **Fora** = fora do escopo.

### 4.1 Empresas (emitente)

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-EMP-01 | Cadastro com CNPJ, razão social, nome fantasia, endereço completo com IBGE, **IE**, IE do substituto tributário por UF (`IEST`), IM e CNAE (para NF-e conjugada), **CRT** (1 Simples, 2 Simples excesso sublimite, 3 Normal, 4 MEI) | M |
| RF-EMP-02 | Consulta de CNPJ (BrasilAPI, já existente) preenchendo os dados | M |
| RF-EMP-03 | Ambiente (homologação/produção), **série** e próximo número por ambiente+série (modelo 55) | M |
| RF-EMP-04 | UF autorizadora derivada da UF do emitente; modo de contingência ativo por empresa | M |
| RF-EMP-05 | Dados do responsável técnico (global) e CSRT por UF | M |
| RF-EMP-06 | Logotipo da empresa no DANFE (prática comum na NF-e, diferente da NFS-e) | F2 |
| RF-EMP-07 | Exportação/importação cifrada (`.nfemp`), como no projeto atual | F2 |

### 4.2 Certificado A1

Igual ao projeto atual (importar `.pfx`, conferir CNPJ e EKU, histórico, alerta de vencimento). **M.**
Adicional: as raízes ICP-Brasil vigentes podem não estar no repositório de confiança do sistema (principalmente Linux/macOS), e vários endpoints SEFAZ usam certificado de servidor ICP-Brasil — prever embarcar as ACs raiz para a validação do **servidor**. **M**

### 4.3 Destinatários

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-DES-01 | PJ (CNPJ), PF (CPF) e **estrangeiro** (`idEstrangeiro`, país BACEN) | M (estrangeiro F3) |
| RF-DES-02 | `indIEDest` (1 contribuinte, 2 isento, 9 não contribuinte), IE, IM, SUFRAMA, e-mail(s) | M |
| RF-DES-03 | Endereço com município IBGE, CEP (ViaCEP, já existente), país | M |
| RF-DES-04 | Consulta de cadastro de contribuinte na SEFAZ (`CadConsultaCadastro4`) para confirmar IE e situação — nem toda UF oferece | F2 |
| RF-DES-05 | Cadastro global com vínculo por empresa, como `pessoa` + `empresa_tomador` | M |
| RF-DES-06 | Transportadoras (CNPJ/CPF, IE, endereço, placa/UF do veículo, RNTC) | M |

### 4.4 Produtos (novo, sem equivalente na NFS-e)

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-PRO-01 | Código, descrição, **NCM** (8 dígitos, validado contra a tabela vigente), **CEST** quando sujeito a ST, **GTIN/EAN** (ou `SEM GTIN`) comercial e tributável, unidade comercial e tributável com fator de conversão, **origem** (0–8), EX TIPI, valor unitário sugerido | M |
| RF-PRO-02 | Tabelas embutidas e versionadas: NCM, CFOP, CEST, unidades, países BACEN, municípios IBGE (já existe), `cClassTrib` do IBS/CBS (já existe para NFS-e) | M |
| RF-PRO-03 | Vínculo do produto a um **perfil de tributação** (§4.5) | M |
| RF-PRO-04 | Importação/exportação por planilha (reaproveita `calamine`) | M |
| RF-PRO-05 | Importar produtos de XMLs de NF-e de entrada | F2 |
| RF-PRO-06 | Controle de estoque | **Fora** (não é ERP) |

### 4.5 Perfis de tributação (motor fiscal)

O ponto mais delicado. Proposta: o usuário (ou a contabilidade) cadastra **perfis** que, combinados com a operação, resolvem os campos de imposto de cada item. O sistema **calcula e valida**, mas não decide qual CST usar.

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-TRI-01 | **Natureza da operação** (`natOp`) com finalidade (`finNFe` 1 normal, 2 complementar, 3 ajuste, 4 devolução), tipo (entrada/saída) e CFOP interno/interestadual/exterior | M |
| RF-TRI-02 | **ICMS** por CST (regime normal: 00, 10, 20, 30, 40, 41, 50, 51, 60, 70, 90) ou **CSOSN** (Simples: 101, 102, 103, 201, 202, 203, 300, 400, 500, 900), modalidade de BC, redução, alíquota, crédito do Simples (`pCredSN`) | M (Simples + Normal sem ST própria) |
| RF-TRI-03 | **ICMS-ST**: MVA, redução, alíquota interna do destino, ST retida anteriormente (CST 60/CSOSN 500) | ST retida: M · cálculo de ST: F2 |
| RF-TRI-04 | **FCP** e FCP-ST por UF | F2 |
| RF-TRI-05 | **DIFAL** para consumidor final não contribuinte em outra UF (grupo `ICMSUFDest`) | F2 |
| RF-TRI-06 | **IPI** (CST, enquadramento, alíquota) — indústria/equiparada | F2 |
| RF-TRI-07 | **PIS/COFINS** por CST (alíquota, isento, não tributado) | M |
| RF-TRI-08 | **IBS/CBS/IS** (NT 2025.002): CST, `cClassTrib`, alíquotas, reduções, totais | M |
| RF-TRI-09 | **`cBenef`** (código de benefício fiscal), exigido em várias UFs quando há redução/isenção — tabela por UF **(conferir)** | F2 |
| RF-TRI-10 | Desonerações (`vICMSDeson`, motivo) | F3 |
| RF-TRI-11 | Valor aproximado dos tributos (`vTotTrib`, Lei 12.741) para consumidor final | F2 |
| RF-TRI-12 | Arredondamentos e totalizadores (`ICMSTot`, `IBSCBSTot`) conferidos item a item (regras de tolerância do MOC) | M |
| RF-TRI-13 | Regime normal com ST própria, exportação (`exporta`, CFOP 7xxx), importação (DI/II), combustíveis, medicamentos, veículos, armas | **Fora** do MVP |

### 4.6 Emissão

Fluxo na tela (mesma lógica de "Emitir nota" + "Revisar"): **empresa → natureza da operação → destinatário → itens → transporte → pagamento/cobrança → informações adicionais → Revisar → Emitir.**

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-EMI-01 | Grade de itens com busca de produto, quantidade, valor, desconto, frete/seguro/outras despesas rateados, impostos calculados pelo perfil e editáveis com aviso | M |
| RF-EMI-02 | Identificação: `tpNF`, `idDest` (1 interna, 2 interestadual, 3 exterior — derivado das UFs), `indFinal`, `indPres`, **`indIntermed`** + dados do intermediador (marketplace) | M |
| RF-EMI-03 | **Transporte**: `modFrete` (0–4, 9), transportadora, veículo, volumes (quantidade, espécie, marca, peso) | M |
| RF-EMI-04 | **Pagamento** (`pag`/`detPag`: `tPag`, valor, troco, cartão/PIX com CNPJ da credenciadora quando exigido) e **cobrança** (`fat`/`dup`) | M |
| RF-EMI-05 | **Documentos referenciados** (`NFref`): chave de NF-e para devolução/complementar/ajuste; NF modelo 1/1A e cupom em F3 | M (chave) |
| RF-EMI-06 | Informações complementares (`infCpl`) e ao fisco (`infAdFisco`) com variáveis, como a descrição da NFS-e | M |
| RF-EMI-07 | **Validação antes de reservar número** (XSD + regras de negócio locais conhecidas), como `Emissor::validar` | M |
| RF-EMI-08 | Chave de acesso de 44 dígitos (cUF, AAMM, CNPJ, mod, série, nNF, tpEmis, cNF, DV módulo 11); `cNF` aleatório, diferente de `nNF` | M |
| RF-EMI-09 | Envio síncrono (`indSinc=1`, uma NF-e por lote). O retorno assíncrono (`NFeRetAutorizacao4`) só enquanto a NT 2023.002 v1.02 não vigorar: produção prevista para 05/04/2027 **(conferir)** | M |
| RF-EMI-10 | Gravar `nfeProc` (NF-e + `protNFe`) exatamente como retornado, com SHA-256 | M |
| RF-EMI-11 | Situações: `reservada`, `enviando`, `autorizada`, `rejeitada`, **`denegada`** (irregularidade do emitente/destinatário: o número fica consumido e a nota não pode ser cancelada), `incerta`, `cancelada`, **`inutilizada`** (só nas UFs que ainda tiverem o serviço; ver RF-POS-03), **`contingencia`** (emitida offline, pendente de transmissão) | M |
| RF-EMI-12 | "Corrigir e emitir" de rejeitada; "Copiar" de autorizada; devolução a partir de uma nota (preenche `NFref`, inverte CFOP, `finNFe=4`) | M |
| RF-EMI-13 | Importação de pedidos por planilha e emissão em lote | F2 |
| RF-EMI-14 | NFC-e (modelo 65, QR Code, CSC) | **Fora** do MVP (decidir) |

**Diferença importante na idempotência:** na NFS-e o Id da DPS é a chave de idempotência e uma rejeição consome o número. Na NF-e a **chave de acesso é a idempotência**: uma NF-e rejeitada **não** consome o número (pode ser reenviada corrigida com o mesmo número, gerando nova chave só se mudar `cNF`/data) e números abandonados precisavam de **inutilização**, que a NT 2023.002 v1.02 elimina (em SP já desativada) **(conferir)**: buracos de numeração deixam de exigir pedido à SEFAZ. A resposta "duplicidade de NF-e" (cStat 204/539) exige consultar o protocolo pela chave antes de qualquer decisão. Registrar em ADR.

### 4.7 Comunicação com a SEFAZ

| Serviço (v4) | Uso | Prior. |
| --- | --- | --- |
| `NFeStatusServico4` | Status do autorizador antes de emitir / para sugerir contingência (respeitar intervalo mínimo) | M |
| `NFeAutorizacao4` / `NFeRetAutorizacao4` | Envio e retorno do lote | M |
| `NFeConsultaProtocolo4` | Reconciliação de incertas e duplicidades, consulta por chave | M |
| `NFeRecepcaoEvento4` | Cancelamento (110111), CC-e (110110), EPEC (110140, no AN) | M |
| `NFeInutilizacao4` | Inutilização de faixa | M |
| `CadConsultaCadastro4` | Consulta de IE | F2 |
| `NFeDistribuicaoDFe` (Ambiente Nacional) | Download de notas emitidas contra o CNPJ (entrada) e das próprias | F3 |
| `NFeRecepcaoEvento4` (AN) | Manifestação do destinatário (210200, 210210, 210220, 210240) | F3 |

Requisitos técnicos:
- **SOAP 1.2** com `nfeDadosMsg`, `Content-Type: application/soap+xml`, mTLS com o e-CNPJ, TLS 1.2+.
- **Tabela de endpoints** por UF autorizadora × ambiente × serviço (SP, MG, PR, RS, BA, GO, MS, MT, PE, AM têm autorizador próprio; SVRS e SVAN atendem as demais **(conferir)**), mais SVC-AN, SVC-RS e Ambiente Nacional. Embutida e versionada, com possibilidade de atualização sem nova versão do app (F2).
- **Consumo indevido (cStat 656):** respeitar limites de consulta (status, distribuição DF-e); o lote deve espaçar requisições.
- Mensagens de rejeição com orientação em português por `cStat`, como `mensagens.rs`.

### 4.8 Contingência (obrigatória — a NFS-e não tem)

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-CON-01 | **SVC-AN / SVC-RS** (`tpEmis` 6/7): mesma emissão on-line em servidor alternativo, ativado quando a SEFAZ da UF anuncia contingência | M |
| RF-CON-02 | **EPEC** (`tpEmis` 4): registra evento prévio no AN, imprime DANFE e transmite a NF-e depois | M |
| RF-CON-03 | **FS-DA** (`tpEmis` 5, formulário de segurança) | **Fora** |
| RF-CON-04 | `dhCont` e `xJust` obrigatórios; nota emitida em contingência entra na fila e é transmitida quando o autorizador voltar; DANFE com indicação de contingência | M |
| RF-CON-05 | Tratamento de nota emitida em contingência que a SEFAZ rejeita depois (cancelar/substituir; prazo) | M |

### 4.9 Pós-emissão

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-POS-01 | Cancelamento com justificativa 15–255 caracteres, aviso de prazo (24 h) | M |
| RF-POS-02 | Carta de correção com contador de sequência (até 20), validação do texto e PDF da CC-e | M |
| RF-POS-03 | ~~Inutilização de faixa, sugerida automaticamente para buracos de numeração~~. Eliminada pela NT 2023.002 v1.02 e já desativada em SP (cStat 998); manter só se alguma UF-alvo ainda tiver o serviço **(conferir)** | ~~M~~ → decidir |
| RF-POS-04 | Reconciliação de incertas ao abrir e pelo botão "Verificar" (consulta por chave) | M |
| RF-POS-05 | Arquivamento `<pasta>/<EMPRESA - CNPJ>/<AAAA-MM>/NFe-<chave>-procNFe.xml` + PDF + XML de eventos | M |
| RF-POS-06 | E-mail com XML e DANFE ao destinatário (e transportador), modelos por empresa, como hoje | M |
| RF-POS-07 | ZIP mensal de XMLs (autorizadas, canceladas, inutilizadas, eventos) para a contabilidade | M |
| RF-POS-08 | Relatórios: faturamento, ICMS/ST/IPI/IBS/CBS por período, por CFOP | F2 |

### 4.10 DANFE

| # | Requisito | Prior. |
| --- | --- | --- |
| RF-DAN-01 | DANFE retrato (e paisagem) conforme MOC, com **código de barras CODE-128C** da chave (gerar as barras em `krilla`, sem dependência nova, ou crate de código de barras justificado) | M |
| RF-DAN-02 | Leiaute da NT 2026.010 com IBS/CBS/IS **(conferir vigência)** | M |
| RF-DAN-03 | Itens paginados (continuação em folhas seguintes), canhoto, fatura/duplicatas, ISSQN, dados adicionais com quebra | M |
| RF-DAN-04 | Marcas: SEM VALOR FISCAL (homologação), CANCELADA, DENEGADA, contingência; DANFE simplificado (NT 2026.002) | M / F2 |
| RF-DAN-05 | Logotipo do emitente | F2 |

### 4.11 Configurações, auditoria e acesso

Iguais ao projeto atual: senha mestra, bloquear, auditoria, aparência (zoom/densidade), SMTP, pasta de saída, backup local e na nuvem, atualização automática. **M.**

---

## 5. Requisitos não funcionais

| # | Requisito |
| --- | --- |
| RNF-01 | **Nenhuma nota perdida ou duplicada** em queda de conexão: validar antes de reservar, gravar `enviando` antes do envio, consultar por chave antes de reenviar, mesma transação para nota + protocolo + auditoria |
| RNF-02 | Leiaute e XSD **versionados por pacote** (PL), escolha por ambiente quando a SEFAZ aplicar NTs em datas diferentes (padrão `LeiauteDps` do projeto atual) |
| RNF-03 | Toda mudança fiscal com teste que valida o XML no XSD (`xmllint`) e assinatura conferida contra `xmlsec1` |
| RNF-04 | Banco cifrado, certificados cifrados, nada de senha/chave/XML completo em log (LGPD) |
| RNF-05 | Emissão de uma nota de 10 itens em < 3 s com SEFAZ normal; DANFE de 200 itens em < 2 s |
| RNF-06 | Windows (alvo principal), Linux e macOS, como hoje |
| RNF-07 | Acessibilidade: teclado completo, contraste 4,5:1 nos dois temas, alto contraste do Windows |
| RNF-08 | Tabelas fiscais (NCM, CFOP, CEST, URLs) atualizáveis sem reinstalar (F2) |

---

## 6. Modelo de dados (rascunho)

Reaproveitados: `pessoa`, `empresa` (+ IE, IEST, CRT, CNAE), `certificado`, `numeracao` (+ modelo), `configuracao`, `auditoria`, `envio_email`.

Novos:

| Tabela | Conteúdo |
| --- | --- |
| `produto` | código, descrição, NCM, CEST, GTINs, unidades e fator, origem, valor, perfil de tributação |
| `perfil_tributacao` | regras de ICMS/ST/IPI/PIS/COFINS/IBS/CBS por regime e tipo de operação (JSON versionado) |
| `natureza_operacao` | `natOp`, finalidade, tipo, CFOP interno/interestadual/exterior, perfil padrão |
| `transportadora` | ou `pessoa` com papel transportadora |
| `nfe` | uma por tentativa: empresa, ambiente, modelo, série, número, chave, `tpEmis`, situação, XML assinado, `nfeProc`, SHA-256, `cStat`/`xMotivo`, `nRec`, `nProt`, enviado_em |
| `nfe_item` | cópia desnormalizada dos itens para relatórios (o XML continua a fonte da verdade) |
| `evento` | tipo (110111, 110110, 110140, 2102xx), sequência, XML, protocolo |
| `inutilizacao` | série, faixa, justificativa, protocolo, XML |
| `contingencia` | período, tipo, justificativa, empresa |

---

## 7. Design (seguindo o design system "Emissor NFS-e")

A identidade continua a mesma — papel creme, tinta, mono em todo número, quadros como o documento impresso, carimbos de situação e picote. O DANFE já é o documento "de quadros" que inspirou o design, então a linguagem se encaixa ainda melhor na NF-e. Recomendo criar um design system irmão "Emissor NF-e" a partir do atual, com estas mudanças:

**Vocabulário**

| NFS-e | NF-e |
| --- | --- |
| Sefin | SEFAZ (e "SVC-AN/SVC-RS", "Ambiente Nacional") |
| Prestador / Tomador | Emitente / Destinatário |
| DPS | — (a NF-e é enviada direto) |
| DANFSe | DANFE |
| Serviço / catálogo | Produto / natureza da operação / perfil de tributação |
| Competência | Data de emissão / data de saída |
| Chave de 50 posições | Chave de 44 dígitos (11 grupos de 4) |

**Carimbos novos** (mantendo a regra "palavra + traço, a cor só reforça")

| Situação | Cor | Traço |
| --- | --- | --- |
| DENEGADA | `vermelho` sem fundo | duplo (final e diferente de rejeitada) |
| INUTILIZADA | `tinta-suave` | contínuo, sem fundo |
| CONTINGÊNCIA | `amarelo` / `amarelo-claro` | tracejado (pendente de transmissão) |
| CC-e Nº n | `caneta` | contínuo, pequeno, ao lado do carimbo principal |

**Componentes**
- Reutilizados sem mudança: Navegação, Cabeçalho (empresa + carimbo do ambiente + certificado, agora com **status da SEFAZ**), Barra, Cartão, Campo, Formulário, Diálogo, Tabela, Quadro, Selo, Aviso, Toast, Trava, Atalhos, Linha do tempo (eventos: autorização, CC-e, cancelamento), Andamento do lote, Busca (destinatário e produto).
- Novos: **Grade de itens** (tabela editável com NCM/CFOP/CST em mono e totais por coluna), **Quadro de impostos** (bases e valores por tributo, como o bloco "Cálculo do imposto" do DANFE), **Totais da nota** (com `valor-destaque`), **Seletor de contingência** (aviso persistente na barra quando ativo), **Danfe** (prévia).
- `data-formato` novos: `ncm`, `cfop`, `cest`, `gtin`, `ie` (máscara por UF), `chave` (44), `placa`.
- Atalhos novos: inserir item (Ctrl+I), duplicar item, ir para totais.

---

## 8. Riscos

| Risco | Impacto | Mitigação |
| --- | --- | --- |
| Motor de tributação incorreto | nota autorizada com imposto errado (autuação) | perfis cadastrados pela contabilidade; o sistema valida coerência, não decide; aviso no README como no projeto atual |
| NTs da Reforma mudando com frequência (IBS/CBS até 2033) | retrabalho contínuo | leiaute versionado, XSD por pacote, testes por leiaute |
| 27 UFs com particularidades (cBenef, CSRT, consulta cadastro, endpoints) | rejeições inesperadas | começar por poucas UFs-alvo e expandir; mensagens por `cStat` |
| Cadeia ICP-Brasil do servidor SEFAZ fora do repositório do sistema | falha de TLS no Linux/macOS | embarcar as raízes ICP-Brasil |
| Contingência mal implementada | nota sem validade ou duplicada | fila de transmissão com estado próprio, testes de queda simulada |
| Consumo indevido (656) | bloqueio temporário do CNPJ no serviço | intervalos mínimos e cache de status |
| Licença (AGPL do código copiado × MIT do modelo) | problema jurídico | decidir antes de copiar |

---

## 9. Roteiro sugerido

- **Fase 0 — prova de conceito (CLI `nfe-poc`)** — **concluída em 01/12/2026** ([spec 0001](specs/0001-nfe-proof-of-concept/spec.md)): status do serviço em homologação com mTLS + SOAP; montar NF-e mínima (1 item, Simples, CSOSN 102, venda interna), assinar, validar no XSD, autorizar em homologação; cancelar. Inutilizar: SP respondeu 998 (serviço desativado).
- **Fase 1 — MVP desktop**: cadastros (empresa, destinatário, transportadora, produto, natureza, perfil), emissão com revisão, DANFE, e-mail, reconciliação, cancelamento, CC-e, contingência SVC + EPEC, ZIP mensal, IBS/CBS.
- **Fase 2**: ICMS-ST calculado, DIFAL, FCP, IPI, cBenef, importação de pedidos e produtos, consulta de cadastro, relatórios, tabelas atualizáveis.
- **Fase 3**: distribuição DF-e e manifestação, exportação, estrangeiro, NFC-e (se decidido).

---

## 10. Perguntas em aberto (decidir antes da primeira spec)

1. **Perfil do cliente:** comércio do Simples Nacional? Indústria (IPI)? Lucro Presumido/Real? Define o tamanho do motor de tributação.
2. **UFs-alvo** no início (endpoints, CSRT, cBenef).
3. **NFC-e** entra no escopo? Muda o cadastro (CSC), o DANFE (QR Code) e o fluxo (contingência offline).
4. ~~**Repositório separado ou app único** NFS-e + NF-e (§2.3).~~ Decidido: repositório separado ([ADR 0004](adr/0004-repositorio-separado-com-crates-copiados.md)).
5. ~~**Licença** do novo projeto.~~ Decidido: AGPL-3.0-only ([ADR 0003](adr/0003-licenca-idioma-e-merge.md)).
7. **Inutilização:** alguma UF-alvo ainda terá o serviço depois da NT 2023.002 v1.02? Se não, RF-POS-03 sai do escopo.
6. **ICMS-ST calculado** já no MVP ou só ST retida anteriormente?

---

## Fontes

- [Portal Nacional da NF-e](https://www.nfe.fazenda.gov.br/portal) — MOC, NTs, schemas e URLs dos web services (fonte oficial; conferir todas as datas aqui)
- [Sovos — NF-e e NFC-e sem IBS/CBS poderão ser rejeitadas](https://sovos.com/pt-br/blog/tributos/nf-e-nfc-e-sem-ibs-cbs-rejeitadas/)
- [Senior — NT 2025.002 v1.51, flexibilização do destaque de IBS e CBS](https://documentacao.senior.com.br/exigenciaslegais/noticias/federal/2026/2026-08-03-nf-e-e-nfc-e-nota-tecnica-no-2025-002-v-1-51-reforma-tributaria-flexibilizacao-do-destaque-dos-campos-e-ibs-e-cbs)
- [Senior — Ato Técnico Conjunto RFB/CGIBS nº 10/2026](https://documentacao.senior.com.br/exigenciaslegais/noticias/federal/2026/2026-10-30-df-e-ato-tecnico-conjunto-rfb-sufis-cgibs-no-10-2026-rfb-e-cgibs-aprovaram-diversos-documentos-tecnicos-relativos-a-docu)
- [Tecnospeed — NT 2025.002: grupos, campos e regras de validação](https://blog.tecnospeed.com.br/?p=26177)
- [CRCSP — NF-e e NFC-e com CNPJ alfanumérico (NT 2026.004)](https://online.crcsp.org.br/portal/noticias/noticia.asp?c=10924)
- [Inventti — NT 2026.010: novo leiaute do DANFE com IBS, CBS e IS](https://inventti.com.br/?p=25143)
- [Senior — NT 2026.002: DANFE simplificado](https://documentacao.senior.com.br/exigenciaslegais/noticias/federal/2026/2026-05-25-nf-e-nfc-e-nota-tecnica-no-2026-002-v-1-00-operacoes-de-vendas-presenciais-e-nao-presenciais-com-impressao-de-danfe-simp)
- [NT 2026.007 — NF-e sem IE (SVRS)](https://www.reformatributaria.com/wp-content/uploads/2026/08/NT2026.007_v1.00-Emissao-de-NF-e-sem-IE-e-RV-LCC.pdf)
- [Inventti — NT 2023.002 v1.02: fim da autorização assíncrona e dos serviços de inutilização](https://inventti.com.br/?p=25243)
- [NT 2023.002 v1.02 (PDF)](https://www.reformatributaria.com/wp-content/uploads/2026/10/NFe_NT2023.002_v1.02-Fim-autorizacao-assincrona-e-inutilizacao.pdf)
- [Senior — NT 2023.002 v1.02: eliminação da autorização assíncrona e da inutilização](https://documentacao.senior.com.br/exigenciaslegais/noticias/federal/2026/2026-10-27-nf-e-nfc-e-nota-tecnica-no-2023-002-versao-1-02-eliminacao-da-autorizacao-assincrona-e-dos-servicos-de-inutilizacao)
- [Forecast Fiscal — inutilização de numeração e o cStat 998](https://forecastfiscal.com.br/guias/inutilizacao-nfe)
- Projeto de referência: `D:\PROJECTS\emissor-de-nota` (`docs/arquitetura.md`, `docs/fiscal.md`, `docs/escopo.md`, `AGENTS.md`) e o design system "Emissor NFS-e"
