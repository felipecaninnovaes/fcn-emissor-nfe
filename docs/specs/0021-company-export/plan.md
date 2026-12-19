# 0021 — Plano técnico

- **Spec:** [spec.md](spec.md)
- **Status:** aprovado

## Abordagem
A exportação e a importação têm quatro partes:
- o formato do arquivo, no `nfe-db`, sem banco;
- a leitura e a gravação dos cadastros, no `nfe-db`, numa transação só;
- o serviço do app, com os arquivos, as travas e a conferência em Produção;
- a interface.

A regra de validação é uma só: o conteúdo do arquivo são os **formulários** do cadastro, e a importação passa cada um pelo mesmo `de_formulario` do diálogo.

**1. Formato `.nfeemp` (`crates/nfe-db/src/pacote.rs`, novo; R3, R4).**
- O formato reaproveita o `Cofre` **sem mudar o `cofre.rs`** (invariante; ADR 0007):
  - `Cofre::criar(senha)` já faz o Argon2id com os parâmetros do cofre, exige 10 caracteres e recusa a senha previsível;
  - `cifrar` e `decifrar` já fazem o AES-256-GCM com contexto (AAD);
  - `Cofre::abrir` já tem os tetos de custo contra um cabeçalho forjado (`cofre.rs:37`) e o verificador que separa a senha incorreta do dado corrompido.
- Os bytes, em ordem:

  | Parte | Tamanho |
  |---|---|
  | identificador `FCN-NFEEMP` | 10 bytes |
  | versão do formato (1), big-endian | `u16` |
  | tamanho do cabeçalho, big-endian | `u32` |
  | `CabecalhoCofre` em JSON: sal, parâmetros e verificador, sem segredo | variável |
  | `nonce ‖ conteúdo cifrado` | variável |
  | SHA-256 de tudo o que vem antes | 32 bytes |

  - O contexto do conteúdo é `fcn-emissor-nfe:empresas:v1:` seguido do cabeçalho em JSON. Assim, um cabeçalho trocado não decifra.
  - O SHA-256 do fim é conferido antes de derivar a chave. Com ele, um byte trocado em qualquer ponto dá "arquivo corrompido", e não "senha incorreta" (CA5).
- `ler(bytes, senha) -> Result<Pacote, ErroPacote>` confere nesta ordem, e cada passo tem o seu erro:
  1. vazio, ou maior que 50 MB;
  2. identificador de outro formato;
  3. versão maior que a suportada ("atualize o app");
  4. SHA-256;
  5. derivação em `tokio::task::spawn_blocking`, como a abertura do cofre (`abertura.rs:106`);
  6. verificador: senha incorreta;
  7. decifrar: corrompido;
  8. JSON.
- `gravar(&Pacote, senha) -> Result<Vec<u8>, ErroPacote>` usa `Cofre::criar`, também em `spawn_blocking`.
- O `ErroPacote` troca as mensagens do `ErroCofre`: `SenhaCurta`, `SenhaFraca` e `SenhaIncorreta` falam da "senha da exportação", nunca da senha mestra. O pacote decifrado fica em `Zeroizing<Vec<u8>>` até virar o `Pacote`.

**2. Conteúdo (tipos em `pacote.rs`; R2).**
- `Pacote { empresas: Vec<EmpresaExportada> }`, em JSON e em camelCase. Cada `EmpresaExportada` tem:
  - `emitente: FormularioEmpresa`;
  - `ambiente`;
  - `aliquotasSnAlteradasEm` e `pCredSnAlteradoEm`;
  - `numeracoes: Vec<{ ambiente, serie, proximoNumero }>`, só dos ambientes que têm linha em `numeracao`;
  - `produtos: Vec<{ formulario: FormularioProduto, ativo }>`;
  - `destinatarios: Vec<{ formulario: FormularioDestinatario, ativo }>`.
- Os formulários são de propósito: a importação valida como o cadastro (R10; casos de borda). Os campos `#[serde(default)]` aceitam arquivos de versões mais antigas sem trocar a versão do formato.
- Conversões novas, com testes de ida e volta: `Empresa → FormularioEmpresa`, `Produto → FormularioProduto` e `Destinatario → FormularioDestinatario`.
  - Precisam de um `texto_e4(u64) -> String` (`125000 → "12,5"`), o inverso de `nfe_core::decimal_e4`.
  - O produto leva o grupo de ICMS do CRT atual do emitente, o mesmo que o diálogo grava (spec 0013, R8).
- Nada mais vai no arquivo: nenhuma nota, certificado, responsável técnico, pasta das notas ou auditoria (CA1).

**3. Marca de conferência (migração `0016_conferir_numeracao.sql`; R6, R7).**
- `ALTER TABLE empresa ADD COLUMN conferir_numeracao INTEGER NOT NULL DEFAULT 0`.
- `Empresa` ganha `conferir_numeracao: bool`, em `SELECT_EMPRESA` e `empresa_de` (`empresas.rs:241`).
- O bloqueio fica em dois lugares:
  - `motivos_de_bloqueio` (`app/src/servicos/notas.rs:40`) ganha o motivo "confira a numeração deste emitente antes de emitir". Revisar (`preparar_em`), Confirmar (`confirmar_sem_pasta`), "Corrigir e reenviar" (`reenviar_sem_pasta`) e a disponibilidade já passam por ela. Status, consulta da nota, cancelamento e cadastros não passam (R6);
  - `Banco::reservar_numero` (`nfe-db/src/notas.rs:264`) recusa dentro da transação, como defesa.
- `alterar_numeracao` não mexe na marca (CA9). A spec 0022 marca todas as empresas depois de restaurar com um `UPDATE` nesta mesma coluna.

**4. Exportação e importação no banco (`crates/nfe-db/src/transferencia.rs`, novo; R2, R5, R6, R9, R10, R11).**
- `Banco::pacote_de(ids) -> Resultado<Pacote>`:
  - só empresas ativas: id desativado ou inexistente é recusado;
  - todos os produtos e destinatários, com os desativados, e a numeração gravada de cada ambiente.
- `Banco::previa_importacao(&Pacote) -> Resultado<Vec<ItemPrevia>>`:
  - `ItemPrevia { cnpj, razaoSocial, ambiente, produtos, destinatarios, jaExiste }`. `jaExiste` procura o CNPJ entre todas as empresas, inclusive as desativadas;
  - recusa o pacote sem empresas e o CNPJ repetido no arquivo.
- `Banco::importar_empresas(&Pacote, cnpjs) -> Resultado<Vec<Importada>>`, com `Importada { cnpj, criada, produtos, destinatarios }`:
  - **Primeiro valida tudo, sem gravar.**
    - Cada emitente passa por `NovaEmpresa::de_formulario`, cada produto por `NovoProduto::de_formulario(f, crt do arquivo)` e cada destinatário por `NovoDestinatario::de_formulario`.
    - Código de produto ou documento de destinatário repetido dentro da mesma empresa é recusado.
    - O erro sai como `empresa 11.222.333/0001-81 (Razão), produto ABC: NCM: motivo`, ou `destinatário <documento>`, ou `emitente` (R10, CA13).
  - **Depois grava numa transação só** (`self.transacao()`, `BEGIN IMMEDIATE`; R10).
    - **Empresa nova** (R6):
      - entra por `inserir_empresa_em(tx, nova, ambiente, datas)`, extraída de `cadastrar_empresa_em` (`empresas.rs:333`). Fica no ambiente do arquivo, com as datas das alíquotas do arquivo e `conferir_numeracao = 1`;
      - a numeração de cada ambiente vai por `gravar_numeracao`;
      - os produtos vão por `inserir_produto_em` (`produtos.rs:399`), com `ativo` do arquivo;
      - os destinatários vão por `inserir_destinatario_em`, extraída de `cadastrar_destinatario`, com `ativo` do arquivo.
    - **Empresa que já existe** (R9):
      - os dados vão por `atualizar_empresa_tx`, extraída de `atualizar_empresa_em` (`empresas.rs:400`), com os valores e as datas do arquivo;
      - o ambiente, a numeração e a marca não mudam. Desativada, volta ativa (CA12);
      - produtos pelo código: o que existe vai por `atualizar_produto_em`, extraída de `atualizar_produto` (tributação inteira e situação), e o que não existe, por `inserir_produto_em`;
      - destinatários pelo documento, do mesmo jeito, com `atualizar_destinatario_em`;
      - o que só existe no destino fica como está.
    - **Auditoria (R11):** um `empresa_importada` por empresa, com `criada` ou `atualizada; N produtos, M destinatários`. Os helpers reaproveitados mantêm os registros de cada item, como na spec 0020.
  - Importar de novo cai no caminho da empresa que já existe, e os `UNIQUE` de `produto` e `destinatario` seguram qualquer duplicação (CA14).
- `Banco::conferir_numeracao_importada(empresa_id, Numeracao, c_stat: Option<u16>)` (R7), numa transação:
  - exige a marca;
  - lê o ambiente atual;
  - passa por `conferir_numeracao` (`numeracao.rs:76`: faixas, número que só sobe a partir do que veio no arquivo, série fixa depois de nota);
  - chama `gravar_numeracao`, tira a marca e audita `numeracao_conferida` com `ambiente X; série S; próximo número N` e, em Produção, o `cStat`.

**5. Serviço do app (`crates/app/src/servicos/transferencia.rs`, novo; R1, R3, R4, R8, R11).**
- `exportar(estado, ids, senha, confirmacao, destino)`. O `destino` é `FnOnce(&str) -> Option<PathBuf>`, que recebe o nome sugerido. A closure deixa testar sem janela.
  - Antes de qualquer arquivo, confere o cofre aberto, que há empresa marcada e que a confirmação é igual à senha (CA2). As mensagens começam pelo campo, como os erros de cadastro (spec 0010, R15).
  - Depois monta o `Pacote` e cifra. A senha fraca é recusada aqui, antes do seletor (CA4).
  - Só então chama `destino("empresas-AAAA-MM-DD.nfeemp")`. Seletor cancelado devolve `None` e nada é gravado.
  - Grava pelo temporário e renomeia, como `gravar_cabecalho` (`cofre.rs:288`).
  - Audita `empresas_exportadas` com os CNPJs, e o `tracing::info!` leva só as quantidades (R11).
- O arquivo escolhido fica do lado Rust: `registrar_arquivo`, como o do `.pfx` (`servicos/certificados.rs`, `Estado.arquivos_escolhidos`). A interface só conhece o índice.
- `abrir(estado, arquivo, senha) -> R<Vec<ItemPrevia>>`:
  - confere o tamanho pelo `metadata` antes de ler (vazio, 50 MB), lê o arquivo e chama `pacote::ler`;
  - calcula a prévia;
  - guarda o `Pacote` em `Estado.pacote_aberto: Mutex<Option<Pacote>>`. Ele é limpo ao importar, em `cancelar_importacao` e em `bloquear` (`servicos/cofre.rs:131`).
- `importar(estado, cnpjs) -> R<Vec<Importada>>`:
  - usa o pacote aberto;
  - `EmAndamento::marcar` em cada empresa que já existe. Empresa ocupada é recusada com o motivo de sempre (caso de borda);
  - `GravacaoEmAndamento` durante a gravação, para o "Bloquear" esperar;
  - o log leva só as quantidades.
- `conferir_numeracao(estado, empresa_id, numeracao, cnpj_digitado, cliente)` (R7, R8):
  - **em Homologação**, grava direto;
  - **em Produção**, passa pelas pré-condições da ativação (spec 0008, R4). Elas saem de `ativar_producao_em` (`servicos/ambiente.rs:93`) para uma função comum, `exigir_producao(sessao, empresa, cnpj_digitado, agora, cliente) -> Result<u16, Recusa { motivo, mensagem }>`: CNPJ confere, responsável técnico, certificado ativo na validade e status 107 da SEFAZ-SP de Produção, feito na hora;
  - a ativação continua auditando `producao_recusada`. A conferência audita `conferencia_recusada` com o motivo, nunca com o CNPJ digitado, e a marca fica;
  - roda com `EmAndamento::marcar`, como a ativação.

**6. Comandos e interface (`comandos.rs`, `main.rs`, `ui/index.html`, `js/transferencia.js` novo, `js/empresas.js`; R1, R5, R7).**
- Comandos:
  - `exportar_empresas(ids, senha, confirmacao)` abre o `save_file` do `tauri_plugin_dialog`, com o nome sugerido e o filtro `nfeemp`, dentro da closure `destino`;
  - `escolher_arquivo_empresas()` usa o `pick_file` com o filtro `nfeemp`;
  - `abrir_arquivo_empresas(arquivo, senha)`, `importar_empresas(cnpjs)`, `cancelar_importacao_empresas()` e `conferir_numeracao(empresaId, numeracao, cnpjDigitado)`.
- Tela Emitentes:
  - botões "Exportar empresas…" e "Importar empresas…";
  - **Exportar:** a lista das ativas, todas desmarcadas, a senha e a confirmação. O erro aparece junto do campo, e o botão fica desabilitado sem empresa marcada;
  - **Importar:** arquivo, senha e "Abrir". Depois, a prévia, com CNPJ, razão social, ambiente, produtos, destinatários e "nova"/"já existe", todas marcadas. "Importar" fica desabilitado sem marcação.
- Cadastro do emitente marcado:
  - o aviso "Confira a numeração antes de emitir" e o botão "Conferir numeração";
  - o diálogo traz a série e o próximo número preenchidos e o aviso de que a outra máquina pode ter emitido depois da exportação. Em Produção, também o campo do CNPJ.
- Na emissão, o motivo do bloqueio aparece pela disponibilidade que já existe.

## Alternativas descartadas
| Alternativa | Por que não |
|---|---|
| Cifra própria em `pacote.rs` | Duplicaria código de criptografia que já está testado; o `Cofre` faz exatamente o que R3 pede |
| Uma função pública nova no `cofre.rs` (por exemplo, conferir a senha sem derivar) | O `cofre.rs` é cópia do NFS-e e não muda (invariante; ADR 0007). Conferir a senha pela própria cifragem, antes do seletor, dá o mesmo resultado |
| Sem SHA-256 no fim | Um byte trocado no sal sairia como "senha incorreta", e o CA5 pede uma mensagem para cada caso |
| Serializar `Empresa`, `Produto` e `Destinatario` tipados | A importação não passaria pelas validações do cadastro (R10), e cada mudança desses tipos mudaria o formato |
| Decifrar de novo no "Importar" | Pediria a senha duas vezes ou exigiria guardá-la. O pacote decifrado fica na memória só até importar, cancelar ou bloquear |
| Marca numa tabela à parte | Uma coluna em `empresa` é mais simples e já vem no `SELECT` do emitente. A 0022 usa a mesma |
| Atualizar a empresa existente com `atualizar_empresa_em` como está | Abre a própria transação e grava "agora" como data das alíquotas; a importação precisa da transação única de R10 e das datas do arquivo |
| Compactar o JSON | Dependência nova. 10.000 produtos dão poucos MB, abaixo do teto de 50 MB |
| Decidir a numeração pela SEFAZ (como a Sefin no NFS-e) | A NF-e não tem consulta de próximo número livre (spec, contexto); quem confirma é o operador |

## Mudanças
| Módulo / arquivo | Mudança | Requisitos |
|---|---|---|
| `crates/nfe-db/src/pacote.rs`, `lib.rs` | formato, cifragem, tipos do conteúdo, `texto_e4` e conversões para formulário | R2, R3, R4 |
| `crates/nfe-db/migrations/0016_conferir_numeracao.sql` | coluna `empresa.conferir_numeracao` | R6, R7 |
| `crates/nfe-db/src/empresas.rs` | `conferir_numeracao` em `Empresa`; `inserir_empresa_em` e `atualizar_empresa_tx` extraídas | R6, R9 |
| `crates/nfe-db/src/produtos.rs` | `atualizar_produto_em` extraída de `atualizar_produto` | R9 |
| `crates/nfe-db/src/destinatarios.rs` | `inserir_destinatario_em` e `atualizar_destinatario_em` extraídas | R6, R9 |
| `crates/nfe-db/src/notas.rs` | `reservar_numero` recusa o emitente marcado | R6 |
| `crates/nfe-db/src/transferencia.rs`, `lib.rs` | `pacote_de`, `previa_importacao`, `importar_empresas` e `conferir_numeracao_importada` | R2, R5, R6, R7, R9, R10, R11 |
| `crates/nfe-db/tests/transferencia.rs` | testes do banco | CA1, CA6 a CA14 |
| `crates/app/src/servicos/notas.rs` | motivo de bloqueio da marca | R6 |
| `crates/app/src/servicos/ambiente.rs` | `exigir_producao` extraída de `ativar_producao_em` | R8 |
| `crates/app/src/servicos/transferencia.rs`, `servicos/mod.rs`, `estado.rs`, `servicos/cofre.rs` | exportar, abrir, importar, conferir; `pacote_aberto` limpo no bloqueio | R1, R3, R4, R7, R8, R11 |
| `crates/app/tests/transferencia.rs` | testes do serviço | CA2 a CA10, CA15 |
| `crates/app/src/comandos.rs`, `main.rs` | comandos e seletores do sistema | R1, R4 |
| `crates/app/ui/index.html`, `js/transferencia.js`, `js/empresas.js`, `estilo.css` | botões, diálogos, prévia, aviso e "Conferir numeração" | R1, R5, R7 |
| `docs/adr/0015-*.md` | formato `.nfeemp` e conferência da numeração | R12 |
| `CHANGELOG.md`, `docs/architecture.md`, `docs/roteiro-app-homologacao-sp.md`, `docs/specs/README.md` | documentação e roteiro | R12 |

## Contratos alterados
- **Arquivo novo `.nfeemp`, versão 1:** formato na ADR 0015. Uma versão maior que a suportada é recusada (R4). Um campo novo opcional nos formulários não muda a versão, porque o `serde(default)` aceita o arquivo antigo.
- **Banco:** migração `0016` com uma coluna `NOT NULL DEFAULT 0`. A versão anterior do app ignora a coluna.
- **IPC (novos):**
  - `exportar_empresas(ids, senha, confirmacao) -> bool`, falso se o seletor for cancelado;
  - `escolher_arquivo_empresas() -> { indice, nome } | null`;
  - `abrir_arquivo_empresas(arquivo, senha) -> ItemPrevia[]`;
  - `importar_empresas(cnpjs) -> Importada[]`;
  - `cancelar_importacao_empresas()`;
  - `conferir_numeracao(empresaId, numeracao, cnpjDigitado) -> Empresa`.

  `Empresa` ganha `conferir_numeracao` no JSON. Nenhum comando existente muda de assinatura.
- **`nfe-db`:** os módulos públicos `pacote` e `transferencia`. As funções `*_em` e `*_tx` extraídas são `pub(crate)`. As públicas atuais continuam iguais por fora.
- **Auditoria (ações novas):** `empresas_exportadas`, `empresa_importada`, `numeracao_conferida` e `conferencia_recusada`.

## Estratégia de teste
| Requisito / CA | Tipo de teste | Onde |
|---|---|---|
| R3 / CA3 | unitário | `pacote::testes::ca3_*`: começa com o identificador; sem CNPJ, razão social ou descrição em claro; não abre com outra senha |
| R3 / CA4 | unitário | `pacote::testes::ca4_*`: senha curta e senha previsível, com a mensagem da senha da exportação |
| R4 / CA5 | unitário + integração | `pacote::testes::ca5_*`: senha errada, byte trocado no cabeçalho, no conteúdo e no SHA-256, outro identificador, versão 2, vazio, acima de 50 MB; `app/tests/transferencia.rs::ca5_banco_nao_muda` |
| R2 / CA1 | integração | `nfe-db/tests/transferencia.rs::ca1_*`: 3 produtos (1 inativo), 2 destinatários, numeração 1/42; sem nota, certificado nem responsável |
| R2 | unitário | ida e volta `texto_e4`/`decimal_e4` e produto → formulário → produto, com todos os CSOSN e CST do ICMS e IBS/CBS |
| R1 / CA2 | integração + manual | `app/tests/transferencia.rs::ca2_*`: nada marcado e confirmação diferente; o `destino` nunca é chamado e nada é gravado. O campo na interface pelo roteiro |
| R5 / CA6 | integração | `nfe-db/tests/transferencia.rs::ca6_*` e `app/tests/transferencia.rs::ca6_*`: "nova" e "já existe", com as contagens |
| R6 / CA7 | integração | `nfe-db`: `reservar_numero` recusa o marcado; `app`: Revisar recusado com a mensagem, Status da SEFAZ (simulada) responde |
| R6, R7 / CA8 | integração | `nfe-db::ca8_*` e `app::ca8_*`: confere 1/50, a marca sai e a revisão passa |
| R7 / CA9 | integração | `nfe-db::ca9_*`: `alterar_numeracao` mantém a marca; `app::ca9_*`: a revisão continua recusada |
| R6, R8 / CA10 | integração | `nfe-db::ca10_*`: entra em Produção e marcada; `app::ca10_*`: sem certificado, CNPJ errado, sem responsável e `cStat` diferente de 107 mantêm a marca, com o motivo |
| R9 / CA11 | integração | `nfe-db::ca11_*`: continua em Produção, 2/300, sem marca; `A` a 12,00 e inativo; `C` criado; `B` igual |
| R9 / CA12 | integração | `nfe-db::ca12_*`: empresa desativada volta ativa, com as notas |
| R10 / CA13 | integração | `nfe-db::ca13_*`: NCM inválido na 2ª empresa; nada gravado e a mensagem com a empresa e o código |
| R10 / CA14 | integração | `nfe-db::ca14_*`: o mesmo pacote duas vezes, com as mesmas contagens |
| R11 / CA15 | integração | `app::ca15_*`: os registros de R11 na auditoria; a senha não aparece na auditoria nem no log capturado |
| Casos de borda | integração | CNPJ repetido no arquivo; pacote sem empresas; empresa ocupada (`EmAndamento`); bloquear durante a importação; código repetido dentro da empresa |
| Desempenho (restrição) | integração `#[ignore]` | `nfe-db::desempenho_5_empresas_10_mil_produtos`, rodado à mão em release |
| R1, R5, R7 (interface) | manual | roteiro do app, passos novos 90 a 96 |
| Invariantes | existentes + novo | `migracoes_imutaveis`; os testes de `ambiente.rs`, `producao.rs`, `empresas.rs` e `produtos.rs` passam sem mudar; `ca11` confere que nenhuma nota muda |

## Riscos e mitigação
- **Ida e volta dos formulários:** se um valor gravado não volta igual, o arquivo não importa. Os testes de ida e volta cobrem cada código da tributação. Um dado antigo que o `de_formulario` atual recusa cai em R10, como a spec pede.
- **Refatorações** de `cadastrar_empresa_em`, `atualizar_empresa_em`, `atualizar_produto`, `cadastrar_destinatario` e `ativar_producao_em`: os testes atuais do `nfe-db` e do app passam sem mudar.
- **Dados pessoais na memória:** o pacote decifrado fica só no `Estado.pacote_aberto` e sai no importar, no cancelar e no bloquear. A senha não vai para o `Estado`, para o log nem para a auditoria.
- **Número na conferência:** a marca só sai com `conferir_numeracao`, que não deixa o número descer. O aviso do diálogo lembra que a outra máquina pode ter emitido depois. Se a duplicidade aparecer mesmo assim, a 539 já é tratada (ADR 0006).
- **Número da ADR:** a 0022 ainda não tem ADR. Se outra entrar antes, esta fica com o próximo número livre.

## Rollback
Reverter a versão do app. A coluna `conferir_numeracao` tem padrão 0 e a versão anterior a ignora, então uma empresa importada e ainda marcada volta a emitir. Por isso, confira a numeração antes de voltar a versão. As empresas importadas são cadastros comuns. Os arquivos `.nfeemp` gerados não têm uso fora do app.

## Decisões que viram ADR
- → [ADR 0015](../../adr/0015-company-export-format-and-numbering-check.md): o formato `.nfeemp` (identificador, versão, cabeçalho do `Cofre`, contexto, SHA-256, conteúdo em formulários) e a regra da numeração (marca na empresa nova, conferência pelo operador, Produção com as travas da ativação).
