# 0022 — Backup cifrado, local e na nuvem

- **Status:** aprovada <!-- rascunho | aprovada | implementada | abandonada -->
- **Autor:** Felipe CN
- **Data:** 2026-12-19
- **ADRs relacionados:** [0007](../../adr/0007-copy-db-vault-and-app-from-nfse.md) (deixou o backup para depois), [0009](../../adr/0009-notes-in-db-and-app-idempotency.md) (as notas ficam no banco), [0011](../../adr/0011-production-environment-and-numbering.md) (numeração por ambiente); no FCN Emissor NFS-e, a arquitetura do backup cifrado e a decisão 0017 (backup na nuvem com servidor próprio)
- **Depende de:** [spec 0021](../0021-company-export/spec.md) (marca de conferir a numeração, R6 a R8); mudança no servidor `emissor-nuvem` (R13)

## Contexto e problema
O banco do app guarda as NF-e assinadas, os retornos, os eventos e os cadastros (ADR 0009). Hoje ele não tem backup. A pasta das notas (spec 0009) guarda o XML e o DANFE de cada nota, mas não os cadastros, a numeração nem as notas rejeitadas ou incertas. O diálogo "Ativar Produção" e a tela de Configurações avisam que "o banco ainda não tem backup". O roteiro de Produção pede para copiar a pasta de dados à mão. Se o disco falhar ou o computador for roubado, a empresa perde o histórico que precisa guardar por 5 anos e a sequência da numeração.

O FCN Emissor NFS-e já resolve isso: o backup `.nfbk` é cifrado com a chave do cofre e roda sozinho ao abrir o cofre. O operador pode testar e restaurar o backup, e enviá-lo para o servidor `emissor-nuvem`. Esta spec traz o mesmo para a NF-e. Há duas diferenças:
- a NF-e não tem consulta de "próximo número livre". Depois de restaurar, cada empresa só volta a emitir depois de o operador conferir a numeração (spec 0021);
- o servidor hoje não separa os aplicativos. Ele passa a guardar o aplicativo de cada backup, para que um cliente e um token sirvam aos dois apps.

## Objetivos
- Um backup cifrado do banco sai sozinho, sem o operador lembrar, e fica numa pasta que ele escolhe.
- O operador pode testar um backup (abrir e conferir sem trocar nada) e restaurá-lo, local ou da nuvem.
- Quem assina o serviço da nuvem tem uma cópia fora do computador. O servidor nunca consegue abrir essa cópia.

## Fora de escopo
- **Cópia da pasta das notas** (XML e DANFE em arquivos): o banco já tem os XMLs. A pasta das notas continua sendo responsabilidade do operador.
- **Backup seletivo por empresa:** é a exportação da spec 0021.
- **Outros destinos de nuvem** (Google Drive, Dropbox, S3 próprio) e agendamento por horário.
- **Cobrança e cadastro de clientes da nuvem:** ficam no painel do servidor, como hoje.
- **Abrir no NF-e um backup do NFS-e, ou o contrário:** os esquemas são diferentes (ADR 0007); o arquivo de um app é recusado pelo outro.

## Requisitos
| ID | Requisito | Prioridade |
|---|---|---|
| R1 | **Formato:** o backup é o banco inteiro (`VACUUM INTO` num temporário) cifrado com a chave do cofre (AES-256-GCM), em blocos de até 1 MiB. O dado autenticado (AAD) de cada bloco amarra o índice e se ele é o último. O cabeçalho leva só o sal e os parâmetros do Argon2id, sem segredo. O arquivo começa com um identificador próprio do NF-e e uma versão, e a extensão também é própria. A senha mestra basta para abri-lo em outra máquina. | obrigatório |
| R2 | **Pasta e nome:** os backups ficam na pasta escolhida em Configurações → Backup (padrão: `backups/` na pasta de dados), com o nome `emissor-nfe-AAAAMMDD-HHMMSS.<extensão>`. A pasta é escolhida pelo seletor do sistema no lado Rust; a interface nunca manda caminho. Depois de cada backup, ficam os 10 mais recentes da pasta, e só os arquivos com o nome do app são apagados. | obrigatório |
| R3 | **Automático:** ao abrir o cofre, se o último backup local tem mais de 20 h ou não existe, um backup é feito em segundo plano, sem travar a tela. Uma falha não impede o uso do app: ela vai para a auditoria e o log e aparece na seção Backup. O build de desenvolvimento faz o backup na própria pasta de dados (`.dev`). | obrigatório |
| R4 | **Manual:** em Configurações → Backup, "Fazer backup agora" gera um backup na hora e mostra o arquivo criado. A seção mostra a pasta, a data do último backup local e, se houver, a do último envio à nuvem e a última falha. | obrigatório |
| R5 | **Testar backup:** "Testar backup…" escolhe um arquivo e pede a senha mestra dele. O backup é decifrado num temporário e conferido (`PRAGMA integrity_check` e versão do esquema). O resultado mostra a data do backup, as empresas e o número de notas de cada uma. Nada muda no banco em uso, e o temporário é apagado. | obrigatório |
| R6 | **Restaurar backup:** "Restaurar backup…" faz o mesmo teste de R5 e mostra o resultado com o aviso de que o banco atual será trocado e de que as notas emitidas depois do backup não estarão nele. Pede uma confirmação. Confirmado, o backup é preparado na pasta de dados, o banco é fechado e o app reinicia. Na abertura, antes de qualquer acesso ao banco, o banco atual (com `-wal`, `-shm` e `.cofre`) é renomeado para `emissor-nfe-antes-da-restauracao-<data>.*` e o restaurado vai para o lugar. Se uma das trocas falhar, as anteriores são desfeitas e o banco antigo continua em uso. | obrigatório |
| R7 | **Depois de restaurar:** ao abrir o cofre pela primeira vez depois da troca, todas as empresas ficam marcadas para conferir a numeração (spec 0021, R6 a R8). A senha mestra passa a ser a do backup restaurado. | obrigatório |
| R8 | **Backup de versão diferente:** um backup com esquema mais novo que o do app é recusado no teste e na restauração, com a mensagem de atualizar o app. Um backup de esquema mais antigo é restaurado e migrado na abertura, como qualquer banco. | obrigatório |
| R9 | **Nuvem, configuração:** Configurações → Backup → Nuvem recebe o endereço do servidor (só `https://`, ou `http://` em `localhost`, sem usuário, senha, `?` ou `#`) e o token (`nfb_` + 43 caracteres base64url, o formato que o painel gera). O token é guardado cifrado com a chave do cofre, nunca aparece de volta na tela e nunca vai para o log nem para a auditoria. "Testar conexão" consulta a situação do cliente. | obrigatório |
| R10 | **Nuvem, envio:** com a nuvem configurada e o cliente ativo, logo depois de cada backup automático ou manual o app envia uma cópia ao servidor, em streaming, com o SHA-256 do arquivo, identificando o aplicativo como NF-e (R13). Falha no envio não apaga o backup local; ela vai para a auditoria (`backup_nuvem_falhou`) e aparece na seção. "Enviar agora" faz um backup e o envia na hora. Se o cliente está desativado no painel, nada é enviado e a seção diz isso. | obrigatório |
| R11 | **Nuvem, restaurar:** "Restaurar da nuvem…" lista os backups do NF-e desse cliente (data e tamanho), com o cliente ativo ou não. O backup escolhido é baixado para um temporário e o SHA-256 da lista é conferido. Depois ele segue o caminho de R6 e R7. | obrigatório |
| R12 | **Avisos atualizados:** os textos que dizem que o banco ainda não tem backup (diálogo "Ativar Produção", aviso da pasta das notas) passam a apontar para Configurações → Backup e para a data do último backup. | obrigatório |
| R13 | **Servidor `emissor-nuvem`** (no repositório do FCN Emissor NFS-e, com spec própria lá): cada backup passa a ter o aplicativo (`nfse` ou `nfe`), informado pelo app no envio e no filtro da lista. Pedido sem aplicativo vale como `nfse`, para as versões já instaladas do NFS-e continuarem funcionando. A lista e o download de um aplicativo nunca mostram backups do outro. A retenção (`MANTER_BACKUPS`) vale por cliente e por aplicativo. O painel mostra o aplicativo de cada backup. A situação e o token continuam por cliente. | obrigatório |
| R14 | **Auditoria e log:** registram cada backup feito (arquivo, tamanho, automático ou manual), cada falha, cada teste, a restauração preparada e a aplicada, cada envio à nuvem e a restauração da nuvem. Nunca a senha mestra, o token ou o conteúdo do backup. | obrigatório |
| R15 | **Documentação:** `CHANGELOG.md` `[Unreleased]`, `docs/architecture.md` (formato, fluxo de restauração, integração com a nuvem na tabela de integrações), `docs/roteiro-app-producao-sp.md` (o backup no lugar da cópia manual da pasta) e um ADR para o formato e a separação por aplicativo no servidor. | obrigatório |

## Critérios de aceite
Cada critério vira pelo menos um teste.

- **CA1 (R1)** — Dado um banco com um emitente e uma nota autorizada, quando o backup é feito, então o arquivo começa com o identificador do NF-e, não contém o CNPJ nem o XML da nota em claro e, restaurado com a senha mestra, tem o mesmo emitente e a mesma nota.
- **CA2 (R1)** — Dado um backup, quando um bloco é removido, repetido, trocado de ordem, alterado ou o arquivo é truncado, então o teste recusa com "backup corrompido" e nada é gravado.
- **CA3 (R1, R5)** — Dado um backup, quando é testado com outra senha mestra, então é recusado com "senha mestra incorreta"; e quando é testado com um arquivo `.nfbk` do NFS-e, então é recusado como "não é um backup do FCN Emissor NF-e".
- **CA4 (R2)** — Dada uma pasta de backup com 10 backups do app e um arquivo `outro.txt`, quando um backup novo é feito, então ficam os 10 mais recentes e `outro.txt` continua lá.
- **CA5 (R3)** — Dado um último backup de 21 h atrás, quando o cofre é aberto, então um backup novo é feito; e dado um de 2 h atrás, então nenhum é feito.
- **CA6 (R3)** — Dada uma pasta de backup sem permissão de escrita, quando o backup automático roda, então o cofre abre normalmente e a falha fica na auditoria e na seção Backup.
- **CA7 (R5)** — Dado um backup válido, quando ele é testado, então o resultado lista as empresas e o número de notas de cada uma, e o banco em uso fica igual, byte a byte.
- **CA8 (R6)** — Dada uma restauração preparada, quando o app abre, então o banco antigo fica como `emissor-nfe-antes-da-restauracao-<data>.db` (com `.cofre`) e o restaurado está no lugar; e dada uma falha simulada na segunda troca, então a primeira é desfeita e o banco antigo abre normalmente.
- **CA9 (R7)** — Dado um backup restaurado com duas empresas, uma em Produção, quando o cofre é aberto, então as duas estão marcadas para conferir a numeração e a emissão é recusada até a conferência.
- **CA10 (R8)** — Dado um backup com versão de esquema maior que a do app, quando é testado ou restaurado, então é recusado com a mensagem de atualizar o app.
- **CA11 (R9)** — Dados um endereço `http://exemplo.com`, `https://u:s@exemplo.com` ou `https://exemplo.com/?x=1`, quando o operador salva, então cada um é recusado; e dado um token salvo, quando a configuração é lida de novo, então o token não é devolvido para a interface e não aparece no banco em claro.
- **CA12 (R10)** — Dado um servidor de teste local, quando um backup é feito com a nuvem configurada, então o servidor recebe o arquivo com o aplicativo `nfe` e o SHA-256 certo; e dado um servidor que responde 500, então o backup local continua lá e a falha é registrada.
- **CA13 (R10)** — Dado um cliente desativado, quando o backup roda, então o local é feito e nada é enviado.
- **CA14 (R11)** — Dada uma lista da nuvem em que o SHA-256 informado não bate com o arquivo baixado, quando o operador restaura, então a restauração é recusada e o temporário é apagado.
- **CA15 (R13)** — Dado um cliente com backups `nfse` e `nfe`, quando o app NF-e lista, então só vê os `nfe`; quando um pedido sem aplicativo lista, então só vê os `nfse`; e a retenção apaga o mais antigo só do aplicativo que passou do limite.
- **CA16 (R14)** — Dados um backup, um envio e uma restauração, quando a auditoria e o log são lidos, então os eventos de R14 estão lá, e nem a senha mestra nem o token aparecem.

## Casos de borda e erros
- **Disco cheio ou pasta removida:** o backup falha sem deixar arquivo pela metade com o nome final (grava num temporário e renomeia). O temporário do `VACUUM INTO` é apagado em qualquer caso.
- **Cofre bloqueado durante o backup:** o backup em andamento termina com a chave que já tinha; um novo só roda com o cofre aberto.
- **Emissão durante o backup:** o `VACUUM INTO` lê um retrato consistente do banco (WAL) e não bloqueia a emissão.
- **Restauração preparada e app fechado sem reiniciar:** a troca acontece na próxima abertura.
- **Restauração preparada de novo:** a preparação nova substitui a anterior.
- **Servidor fora do ar, sem rede ou com o certificado TLS inválido:** a falha é registrada e o backup local fica. Sem tentativas em laço: a próxima tentativa é no próximo backup.
- **Token trocado no painel:** o envio recebe 401 e a seção diz para colar o token novo.

## Invariantes (o que não pode mudar)
- `synchronous = FULL`, o formato do `.cofre` e o `cofre.rs` copiado do NFS-e (ADR 0007) não mudam.
- O backup nunca é gravado em claro, nem como temporário. A cópia do `VACUUM INTO` já sai cifrada pelo SQLCipher, e mesmo assim fica na pasta de dados, que é só do usuário, e não na temporária do sistema (o NFS-e usa a temporária). A mesma regra vale para os XSD (`docs/architecture.md`).
- A senha mestra e o token nunca saem do computador; o servidor recebe só o arquivo cifrado.
- O NFS-e já instalado continua enviando, listando e restaurando como hoje depois da mudança do servidor (R13).
- A emissão, a numeração e as notas não mudam por causa do backup; a restauração é a única operação que troca o banco, e só pela troca na abertura.

## Restrições
- **Segurança:** o token é um segredo do cliente, guardado como o CSRT (cifrado no banco). Só HTTPS fora do `localhost`. O tamanho de um arquivo restaurado é limitado (500 MB, o teto do servidor) antes de decifrar.
- **Privacidade:** o servidor vê só o tamanho, a data, o SHA-256 e o aplicativo de cada backup.
- **Dependências:** de preferência nenhuma nova. O cliente HTTP é o que o `nfe-sefaz` já usa. Se faltar algo (o `url`, por exemplo), a justificativa vai no PR, com `just deny`.
- **Testes:** nenhum teste, script ou CI usa um servidor real; a nuvem é testada com um servidor local.
- **Desempenho:** o backup de um banco de 200 MB não trava a interface; roda fora da thread da janela.

## Questões em aberto
- [ ] A extensão e o identificador do arquivo (`.nfebk`?) ficam para o ADR de R15.
- [ ] Como o app informa o aplicativo ao servidor (cabeçalho ou parâmetro) fica para a spec do servidor, desde que cumpra R13.

## Histórico de mudanças
| Data | Mudança | Motivo |
|---|---|---|
| 2026-12-19 | Aprovada | Entrevista com o usuário |
