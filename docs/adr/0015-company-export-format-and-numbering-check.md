# 0015 — Formato `.nfeemp` e conferência da numeração pelo operador

- **Status:** aceito
- **Data:** 2026-12-19
- **Decisores:** Felipe CN

## Contexto
A [spec 0021](../specs/0021-company-export/spec.md) leva uma ou mais empresas de uma máquina para outra: o emitente, a numeração, os produtos e os destinatários. Ficam de fora as notas, os certificados e as configurações da máquina. Cada máquina tem o próprio banco, cifrado pela senha mestra (ADR 0007). Por isso, o arquivo precisa de uma cifra própria, com uma senha que o operador escolhe na hora. O [plano](../specs/0021-company-export/plan.md) marcou duas decisões difíceis de reverter, que este ADR registra: o formato do arquivo, que fica nas mãos das pessoas e precisa continuar abrindo nas versões seguintes do app, e a regra que decide quando a empresa importada pode emitir.

Forças em jogo:
- **Dados de terceiros:** o arquivo leva CPF, CNPJ, endereço e e-mail de destinatários. Ele vai sempre cifrado, nunca com a senha mestra, e a senha segue as mesmas regras da senha mestra (spec 0021, R3).
- **Código copiado:** o `cofre.rs` é cópia do Emissor de NFS-e e não muda (ADR 0004 e ADR 0007). Não pode entrar dependência nova (spec 0021, Restrições).
- **Mensagens próprias:** senha errada, arquivo corrompido, arquivo de outro formato e arquivo de versão mais nova recusam cada um com a sua mensagem (R4, CA5).
- **Mesmas validações do cadastro:** o que o arquivo traz passa pelas validações do cadastro, e um dado que a versão atual recusa desfaz a importação inteira (R10).
- **Numeração sem consulta:** a NF-e não tem consulta de "próximo número livre". A colisão só aparece no envio, como duplicidade 539 (ADR 0006). A outra máquina pode ter emitido depois da exportação.
- **Formato do NFS-e:** no Emissor de NFS-e, a exportação (`.nfemp`, decisão 0015 de lá) trava a numeração até uma consulta à Sefin. Aqui não há consulta equivalente, e a spec descarta a compatibilidade com o `.nfemp`.

## Opções consideradas
### Formato do arquivo
1. **Contêiner próprio sobre o `Cofre` existente, com o conteúdo nos formulários do cadastro.** O `Cofre::criar(senha)` deriva a chave (Argon2id com os parâmetros do cofre) e cifra (AES-256-GCM com contexto). O cabeçalho do cofre (sal, parâmetros e verificador) vai em claro no arquivo, e um SHA-256 fecha o arquivo.
   - Prós:
     - reaproveita criptografia já testada, sem mudar o `cofre.rs` e sem dependência nova;
     - a regra da senha e o teto de custo contra um cabeçalho forjado vêm junto;
     - o verificador separa "senha incorreta" de "corrompido", e o SHA-256 faz um byte trocado no sal sair como "corrompido";
     - os formulários passam pelo mesmo `de_formulario` do cadastro, e um campo opcional novo não muda a versão do formato.
   - Contras:
     - o formato herda os rótulos e os parâmetros do cofre: se o cofre mudar, o `.nfeemp` muda junto ou precisa de versão nova;
     - os formulários são texto, então a exportação precisa das conversões de volta (`texto_e4`), com testes de ida e volta.
2. **Cifra própria, escrita para o arquivo.**
   - Prós: o formato fica independente do cofre.
   - Contras: duplica código de criptografia e os testes dele, sem ganho para o que a spec pede.
3. **Compatível com o `.nfemp` do NFS-e.**
   - Prós: um formato só para os dois apps.
   - Contras:
     - os cadastros são outros (IE, CRT, tributação do produto, destinatários de qualquer UF);
     - a regra da numeração é outra;
     - a spec descarta a compatibilidade.
4. **Arquivo aberto (ZIP com JSON ou planilha) e cifra opcional.**
   - Prós: dá para ler fora do app.
   - Contras: com dados de terceiros, a cifra não pode ser opcional (R3). Uma planilha também abriria espaço para edição à mão fora das validações.

### Quando a empresa importada pode emitir
1. **Marca de conferência na empresa nova.** A empresa nova não emite até o operador confirmar a série e o próximo número. Em Produção, a confirmação passa pelas travas da ativação de Produção: CNPJ digitado, certificado, responsável técnico e status 107 na hora.
   - Prós: o operador, que é quem sabe se a outra máquina emitiu, decide antes da primeira nota, e o número nunca desce.
   - Contras: um passo a mais depois de importar.
2. **Confiar na numeração do arquivo.**
   - Prós: emite logo depois de importar.
   - Contras: se a outra máquina emitiu depois da exportação, a primeira nota cai em duplicidade (539). Em Produção, isso é retrabalho com a SEFAZ.
3. **Esperar uma consulta à SEFAZ, como a Sefin no NFS-e.**
   - Contras: a NF-e não tem esse serviço.

## Decisão
Escolhemos o **contêiner sobre o `Cofre`, com o conteúdo nos formulários** (opção 1 do formato), e a **marca de conferência na empresa nova** (opção 1 da numeração). A primeira reaproveita o que já está testado sem tocar no código copiado e valida o arquivo como o cadastro. A segunda põe a decisão com quem tem a informação, já que a SEFAZ não a dá.

Os bytes do `.nfeemp`, versão 1, em ordem:

| Parte | Tamanho |
|---|---|
| identificador `FCN-NFEEMP` | 10 bytes |
| versão do formato, big-endian | `u16` |
| tamanho do cabeçalho, big-endian | `u32` |
| `CabecalhoCofre` em JSON: sal, parâmetros e verificador | variável |
| `nonce ‖ conteúdo cifrado` | variável |
| SHA-256 de tudo o que vem antes | 32 bytes |

- O contexto (AAD) do conteúdo é `fcn-emissor-nfe:empresas:v1:` seguido do cabeçalho em JSON.
- O conteúdo decifrado é o JSON do pacote (`{ empresas: [...] }`). Cada empresa tem:
  - o `FormularioEmpresa`;
  - o ambiente e as datas das alíquotas;
  - a numeração de cada ambiente;
  - os produtos e os destinatários, cada um com o seu formulário e a sua situação.
- A leitura confere nesta ordem:
  1. vazio, ou maior que 50 MB;
  2. identificador;
  3. versão maior que a suportada;
  4. SHA-256;
  5. derivação da chave;
  6. verificador;
  7. decifrar;
  8. JSON.
- Um campo opcional novo nos formulários não muda a versão. Uma mudança que a versão anterior do app leria errado aumenta a versão.

A regra da numeração:
- A empresa nova entra com a numeração do arquivo e com `empresa.conferir_numeracao = 1`.
- Enquanto a marca existir, a revisão, a confirmação, o reenvio e a reserva do número recusam a emissão.
- A marca só sai pela conferência, que grava a série e o próximo número do ambiente atual pelas regras de `conferir_numeracao`: o número só sobe e a série fica fixa depois da primeira nota. Em Produção, a conferência também exige as pré-condições da ativação ([spec 0008](../specs/0008-production-environment/spec.md), R4).
- Importar de novo uma empresa que já existe nunca mexe na numeração, no ambiente nem na marca dela.

## Consequências
- ✅ Nenhuma dependência nova e nenhuma mudança no `cofre.rs`. O arquivo tem a mesma resistência à força bruta que o cofre.
- ✅ Cada falha de abertura tem a sua mensagem, e nada é gravado antes de o pacote inteiro passar pelas validações do cadastro.
- ✅ A primeira nota de uma empresa importada sai com um número que o operador confirmou. Em Produção, isso passa pelas mesmas travas da ativação.
- ✅ A marca é uma coluna em `empresa`, e a restauração do backup ([spec 0022](../specs/0022-encrypted-backup/spec.md), R7) a reaproveita para marcar todas as empresas.
- ⚠️ O `.nfeemp` depende do `CabecalhoCofre` e dos parâmetros do cofre. Mudar o cofre (o que já exige ADR) obriga a decidir também a versão deste formato.
- ⚠️ Os formulários são texto, então cada campo novo de cadastro precisa de conversão de ida e volta, e um campo esquecido some na exportação. Os testes de ida e volta do pacote são a proteção.
- ⚠️ A conferência é uma decisão humana. Se o operador confirmar um número que a outra máquina já usou, a duplicidade (539) continua tratada como hoje (ADR 0006).
- ⚠️ Voltar para uma versão do app sem a migração 0016 ignora a marca, e uma empresa importada e ainda não conferida volta a emitir.
