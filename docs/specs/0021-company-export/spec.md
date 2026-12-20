# 0021 — Exportar e importar empresas entre máquinas

- **Status:** implementada <!-- rascunho | aprovada | implementada | abandonada -->
- **Autor:** Felipe CN
- **Data:** 2026-12-19
- **ADRs relacionados:** [0007](../../adr/0007-copy-db-vault-and-app-from-nfse.md) (banco, cofre e app copiados do NFS-e; deixou a exportação para depois), [0011](../../adr/0011-production-environment-and-numbering.md) (ambiente e numeração por emitente); no FCN Emissor NFS-e, a decisão 0015 (exportação de empresas: só cadastros)

## Contexto e problema
Cada máquina tem o próprio banco cifrado. Hoje, para emitir por uma empresa em outro computador (o do sócio, um notebook novo, o escritório de contabilidade), é preciso cadastrar de novo o emitente, todos os produtos, com a tributação de cada um, e os destinatários. Copiar a pasta de dados leva o banco inteiro e exige a mesma senha mestra: serve para trocar de máquina, não para levar só uma empresa. A [análise de requisitos](../../analise-de-requisitos.md) prevê no MVP o que o NFS-e já tem, e a exportação de empresas é uma dessas peças.

No FCN Emissor NFS-e, a exportação (`.nfemp`, decisão 0015) leva só cadastros, cifrados com uma senha própria, e trava a numeração da empresa nova até uma consulta à Sefin. A NF-e não tem consulta de "próximo número livre": a colisão só aparece no envio, como duplicidade (539, [ADR 0006](../../adr/0006-duplicidade-539-e-denegacao.md)). Por isso, aqui, quem confirma a numeração é o operador, antes da primeira emissão.

## Objetivos
- O operador marca uma ou mais empresas e gera um arquivo cifrado com uma senha que ele escolhe.
- Em outra máquina, ele abre o arquivo com essa senha, vê uma prévia, escolhe as empresas e importa tudo de uma vez.
- Empresa nova no destino não emite enquanto o operador não confirma a série e o próximo número. Em Produção, essa confirmação tem as mesmas travas da ativação de Produção.

## Fora de escopo
- **Notas, XMLs, DANFEs, tentativas, cancelamentos, CC-e e auditoria:** ficam na origem. Levar o histórico é papel do backup (spec própria).
- **Certificado A1:** nunca vai no arquivo. No destino, o operador importa o `.pfx` de novo.
- **Configurações da máquina:** responsável técnico (com o CSRT), pasta das notas, aparência.
- **Transferir a empresa** (bloquear a emissão na origem) ou sincronizar as duas máquinas.
- **Formato aberto ou planilha:** o arquivo só é lido por este app. Não é compatível com o `.nfemp` do NFS-e.
- **Empresas desativadas na origem:** não aparecem para exportar.

## Requisitos
| ID | Requisito | Prioridade |
|---|---|---|
| R1 | **Exportar:** em Empresas, "Exportar empresas…" abre um diálogo com as empresas ativas marcáveis (todas desmarcadas), o campo da senha da exportação com a confirmação, e "Exportar…", que pede onde salvar o arquivo `.nfeemp` (nome sugerido `empresas-AAAA-MM-DD.nfeemp`). Exportar exige o cofre aberto e pelo menos uma empresa marcada. | obrigatório |
| R2 | **Conteúdo do arquivo:** para cada empresa marcada, os dados do emitente (CNPJ, razão social, nome fantasia, IE, CRT, endereço, telefone, e-mail, ambiente atual, alíquotas do IBS/CBS e do crédito do Simples, com as datas de alteração, e a dispensa do IBS/CBS do Simples), a série e o próximo número de cada ambiente que tiver numeração, todos os produtos (ativos e inativos, com a situação, a tributação e as informações adicionais) e todos os destinatários (ativos e inativos, com a situação). Nada além disso. | obrigatório |
| R3 | **Cifragem:** o conteúdo vai inteiro cifrado com a senha da exportação, por Argon2id e AES-256-GCM, com os parâmetros e as regras de senha do cofre (mínimo de 10 caracteres, não previsível). A senha mestra nunca é usada. O arquivo começa com um identificador e uma versão do formato. A senha não é guardada, nem registrada em log ou auditoria. | obrigatório |
| R4 | **Abrir o arquivo:** em Empresas, "Importar empresas…" escolhe um `.nfeemp` (até 50 MB) e pede a senha. Senha errada, arquivo corrompido, de outro formato ou de versão mais nova recusam com uma mensagem própria para cada caso, e nada é gravado. | obrigatório |
| R5 | **Prévia:** com o arquivo aberto, o diálogo lista as empresas do arquivo com CNPJ, razão social, ambiente, número de produtos e de destinatários e se a empresa é **nova** ou **já existe** neste computador. Todas vêm marcadas; o operador desmarca as que não quer e confirma "Importar". | obrigatório |
| R6 | **Empresa nova:** é cadastrada com os dados do arquivo, no ambiente que tinha na origem, com os produtos e destinatários (e a situação de cada um) e com a numeração do arquivo. Fica marcada para **conferir a numeração**: Revisar, Confirmar e "Corrigir e reenviar" recusam a emissão com a mensagem de que é preciso conferir a numeração. Status da SEFAZ, consultas e cadastros continuam liberados. | obrigatório |
| R7 | **Conferir a numeração:** no cadastro do emitente marcado, "Conferir numeração" abre um diálogo com a série e o próximo número do ambiente atual, preenchidos com os do arquivo e editáveis, e o aviso de que a outra máquina pode ter emitido números depois da exportação. Confirmar grava a série e o número e tira a marca. Mudar só a série e o número pelo cadastro não tira a marca. | obrigatório |
| R8 | **Conferir em Produção:** se o ambiente atual do emitente marcado é Produção, a confirmação de R7 pede o CNPJ digitado e passa pelas pré-condições da ativação de Produção ([spec 0008](../0008-production-environment/spec.md), R4): certificado ativo dentro da validade, responsável técnico cadastrado e consulta de status à SEFAZ-SP de Produção com resposta 107, feita na hora. Se alguma falha, a marca fica, e o motivo aparece. | obrigatório |
| R9 | **Empresa que já existe** (mesmo CNPJ): atualiza os dados do emitente de R2, menos o ambiente. Produtos são gravados pelo código e destinatários pelo documento: o que existe é atualizado (inclusive a situação), o que não existe é criado, e o que existe só no destino fica como está. Ambiente, numeração, marca de conferência, certificados e notas do destino não mudam. Empresa desativada no destino volta ativa. | obrigatório |
| R10 | **Tudo ou nada:** todas as empresas marcadas são gravadas numa transação só. Um item inválido (NCM, CFOP, CST, combinação de tributação, município, IE) desfaz tudo e a mensagem diz a empresa e o item. Importar o mesmo arquivo duas vezes não duplica nada. | obrigatório |
| R11 | **Auditoria e log:** a exportação registra os CNPJs exportados; a importação registra cada empresa criada ou atualizada, com o número de produtos e de destinatários; a conferência registra a série e o número confirmados e o ambiente. Nunca a senha da exportação nem o conteúdo do arquivo. | obrigatório |
| R12 | **Documentação:** `CHANGELOG.md` `[Unreleased]`, `docs/architecture.md` (formato `.nfeemp`, fluxo de importação e a marca de conferência) e um ADR para o formato do arquivo e a regra da numeração. | obrigatório |

## Critérios de aceite
Cada critério vira pelo menos um teste.

- **CA1 (R1, R2)** — Dado um emitente com 3 produtos (1 inativo), 2 destinatários e numeração de Homologação série 1 número 42, quando ele é exportado, então o pacote decifrado tem os dados do emitente, os 3 produtos com a situação e a tributação, os 2 destinatários e a numeração série 1, próximo 42, e não tem nota, certificado nem responsável técnico.
- **CA2 (R1)** — Dado o diálogo de exportação sem empresa marcada ou com senha e confirmação diferentes, quando o operador clica "Exportar…", então nada é gerado e o motivo aparece junto do campo.
- **CA3 (R3)** — Dado um arquivo exportado, quando seus bytes são lidos, então ele começa com o identificador do formato, não contém o CNPJ, a razão social nem a descrição de nenhum produto em claro, e só abre com a senha da exportação, não com a senha mestra.
- **CA4 (R3)** — Dada uma senha de exportação com menos de 10 caracteres ou previsível, quando o operador exporta, então a exportação é recusada com a regra da senha.
- **CA5 (R4)** — Dado um arquivo `.nfeemp`, quando ele é aberto com a senha errada, com um byte trocado, com outro identificador ou com uma versão maior que a suportada, então cada caso recusa com a sua mensagem e o banco não muda.
- **CA6 (R5)** — Dado um arquivo com uma empresa que já existe no destino e uma que não existe, quando ele é aberto, então a prévia mostra uma como "já existe" e a outra como "nova", com o número de produtos e de destinatários de cada uma.
- **CA7 (R6)** — Dada uma empresa nova importada em Homologação, quando o operador tenta Revisar uma emissão, então a emissão é recusada com a mensagem de conferir a numeração, e o Status da SEFAZ continua funcionando.
- **CA8 (R6, R7)** — Dada uma empresa importada marcada, quando o operador confirma a numeração com série 1 e próximo 50, então a numeração do ambiente atual passa a série 1, próximo 50, a marca sai e a emissão é liberada.
- **CA9 (R7)** — Dada uma empresa marcada, quando o operador muda a série e o número pelo cadastro, sem "Conferir numeração", então a marca continua e a emissão continua recusada.
- **CA10 (R6, R8)** — Dada uma empresa que estava em Produção na origem, quando ela é importada, então entra em Produção e marcada; e quando o operador confere a numeração sem certificado ativo, com o CNPJ digitado errado, sem responsável técnico ou com o status de Produção diferente de 107, então a marca fica e o motivo aparece.
- **CA11 (R9)** — Dada uma empresa que já existe no destino em Produção, com numeração série 2 próximo 300, um produto `A` com preço 10,00 e um produto `B` que não está no arquivo, quando é importado um arquivo dessa empresa em Homologação com o produto `A` a 12,00 e inativo e um produto `C`, então o destino continua em Produção com série 2 próximo 300 e sem marca, `A` passa a 12,00 e inativo, `C` é criado e `B` fica como estava.
- **CA12 (R9)** — Dada uma empresa desativada no destino, quando o arquivo com o mesmo CNPJ é importado, então ela volta ativa, com as notas que já tinha.
- **CA13 (R10)** — Dado um arquivo com duas empresas em que um produto da segunda tem um NCM inválido, quando a importação é confirmada, então nenhuma das duas é gravada e a mensagem cita a empresa e o código do produto.
- **CA14 (R10)** — Dado um arquivo já importado, quando ele é importado de novo, então o número de empresas, produtos e destinatários do destino não muda.
- **CA15 (R11)** — Dadas uma exportação e uma importação, quando a auditoria e o log são lidos, então há os registros de R11, e a senha da exportação não aparece em nenhum deles.

## Casos de borda e erros
- **Entrada vazia, nula, no limite ou inválida:** arquivo vazio ou maior que 50 MB é recusado antes de derivar a chave; arquivo sem empresas é recusado na prévia; desmarcar todas as empresas na prévia desabilita "Importar".
- **Dados que o destino recusa:** os dados passam pelas mesmas validações do cadastro (CNPJ, IE, município IBGE, NCM, CFOP, CST e combinações da tributação). Um arquivo gerado por uma versão que aceitava algo que a atual recusa cai em R10.
- **Mesmo CNPJ duas vezes no arquivo:** recusado na abertura.
- **Empresa ocupada no destino** (emissão ou consulta em andamento): a importação que a atualiza espera ou é recusada com o motivo, como as outras operações que mudam o emitente.
- **Concorrência ou repetição:** importar de novo atualiza sem duplicar (CA14). Exportar de novo gera outro arquivo, independente do anterior.
- **Cofre bloqueado no meio:** exportar e importar exigem o cofre aberto; a operação em andamento termina ou é desfeita inteira.

## Invariantes (o que não pode mudar)
- O banco, o `.cofre` e a senha mestra do destino não mudam; o arquivo não traz nem pede a senha mestra.
- A numeração só sobe pela reserva da emissão (ADR 0009) e pela conferência de R7. A importação de uma empresa que já existe nunca mexe na numeração do destino.
- Nenhuma nota, tentativa ou evento é criado, alterado ou apagado pela importação.
- O ambiente de uma empresa que já existe no destino só muda pela ativação de Produção ou pela volta para Homologação (spec 0008).
- O formato do `.cofre` e o `cofre.rs` copiado do NFS-e não mudam (ADR 0007).

## Restrições
- **Segurança:** o arquivo leva dados de terceiros (CPF, CNPJ, endereço e e-mail de destinatários). Por isso vai sempre cifrado, com uma senha que só o operador conhece. A derivação usa `spawn_blocking`, como a abertura do cofre.
- **Privacidade:** nada sai do computador; a exportação grava só onde o operador escolheu.
- **Dependências:** nenhuma nova; Argon2id, AES-GCM e serde já estão no `nfe-db`.
- **Desempenho:** abrir e importar um arquivo com 5 empresas e 10.000 produtos em menos de 10 s, fora a derivação da chave.

## Questões em aberto
- [ ] O nome da extensão (`.nfeemp`) e o identificador do formato ficam para o ADR de R12.

## Histórico de mudanças
| Data | Mudança | Motivo |
|---|---|---|
| 2026-12-19 | Aprovada | Entrevista com o usuário |
| 2026-12-19 | Implementada | Branch `feat/0021-company-export` (T1 a T10) |
