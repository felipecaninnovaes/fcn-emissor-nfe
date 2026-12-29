# Changelog

Todas as mudanças relevantes para usuários deste projeto. Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versionamento [SemVer](https://semver.org/lang/pt-BR/).

## [Unreleased]

### Added
- Exportar e importar empresas entre computadores: "Exportar empresas…" na tela Emitentes grava um arquivo `.nfeemp` com os emitentes marcados, os produtos e os destinatários (ativos e inativos, com a tributação) e a numeração de cada ambiente, cifrado com uma senha da exportação própria, com as regras da senha mestra; a própria senha mestra é recusada. O arquivo não leva notas, certificados nem o responsável técnico. "Importar empresas…" abre o arquivo com essa senha e mostra uma prévia com cada empresa como **nova** ou **já existe**:
  - a nova entra no ambiente que tinha na origem, com a numeração do arquivo;
  - a que já existe tem os dados, os produtos (pelo código) e os destinatários (pelo documento) atualizados, sem mudar o ambiente, a numeração, os certificados nem as notas daqui, e volta ativa se estava desativada.

  A importação é tudo ou nada: um item inválido não grava nada, e a mensagem diz a empresa e o item. A exportação faz a mesma conferência e recusa, com a empresa e o item, um cadastro que a importação não aceitaria (por exemplo, um produto sem CST do ICMS num emitente que passou ao Regime Normal). Senha errada, arquivo corrompido, de outro formato ou de versão mais nova recusam com uma mensagem para cada caso.
- "Conferir numeração" do emitente importado: a empresa nova só emite depois que o operador confirma a série e o próximo número (a outra máquina pode ter emitido depois da exportação). Até lá, Revisar, Confirmar e "Corrigir e reenviar" recusam, e a lista de emitentes mostra "Conferir numeração". Em Produção, a conferência pede o CNPJ digitado e passa pelas mesmas travas da ativação: certificado válido, responsável técnico e status 107 da SEFAZ-SP de Produção, consultado na hora.

### Changed
- Cadastro de produto mais largo e em blocos: "Produto" (código, descrição, NCM, unidade e preço), "ICMS e CFOP", "IBS e CBS" (com a atividade no Simples) e "Informações adicionais". Os campos e as regras não mudam.

### Fixed
- "Bloquear" deixa todos os dados no arquivo `emissor-nfe.db`. Antes, parte podia ficar no `emissor-nfe.db-wal` ao lado, e quem copiasse só o `.db` (com o `.cofre`) logo depois levava o banco sem as últimas gravações.

## [0.2.0] - 2026-12-18

### Added
- Informações adicionais do produto (`infAdProd`): texto padrão opcional no cadastro do produto e um campo em cada linha da emissão, que começa com o texto do produto e pode ser editado ou apagado (por exemplo, número de série, lote ou garantia). "Aplicar a todos" copia o texto de uma linha para as outras. O texto vai no `infAdProd` do item, aparece na revisão e sai no DANFE abaixo da descrição, em cinza. Texto com mais de 500 caracteres ou com caractere que a NF-e não aceita é recusado antes de reservar o número.
- NCM pela tabela do Siscomex no cadastro de produto: o campo NCM busca por código ou pela descrição da mercadoria e mostra a descrição do código embaixo dele, ou um aviso se o código não está na tabela (o produto ainda pode ser salvo). A descrição também aparece como dica no NCM da lista de produtos e na busca de produto da emissão.
- Importação de produtos por CSV: "Importar produtos (CSV)" na tela Produtos lê um CSV no layout padrão do programa, o mesmo da exportação de produtos do Bling (até 10 MB e 10.000 produtos) e mostra uma prévia antes de gravar. Na prévia:
  - cada linha aparece com o seu número no arquivo, e o erro de cada uma fica junto do campo;
  - dá para corrigir os campos (inclusive digitar o código que falta), desmarcar linhas e filtrar só as com erro;
  - uma opção decide se os códigos já cadastrados são ignorados ou atualizados (descrição, NCM, unidade, preço, origem e informações adicionais; a tributação e a situação ficam).

  A gravação é tudo ou nada. Os produtos novos entram com a tributação padrão do cadastro, e os "Inativo" entram desativados. Só para emitentes do Simples Nacional: o CSV não traz o CST do ICMS do Regime Normal.

## [0.1.0] - 2026-12-17

Primeira versão publicada do app `emissor-nfe`, com instaladores para Windows, macOS e Linux e atualização automática.

### Added
- CLI `nfe-poc` (prova de conceito, só homologação da SEFAZ-SP): `status`, `emitir`, `consultar`, `cancelar`, `inutilizar` e `danfe`.
- NF-e modelo 55 no leiaute 4.00 com o grupo IBS/CBS, assinada (XMLDSIG) e validada no XSD oficial (`xmllint`) antes do envio.
- Reconciliação pela chave de acesso em caso de envio incerto ou duplicidade; a CLI nunca reenvia sozinha.
- DANFE simples em PDF com código de barras CODE-128 da chave (subconjunto C; com CNPJ alfanumérico, C nos dígitos e B nas letras).
- Código de saída 2 quando a SEFAZ recusa, denega ou deixa a situação incerta.
- Opção `xsd` no `nfe-poc.toml`; caminhos relativos da configuração valem a partir da pasta do arquivo.
- Tratamento de NF-e denegada (110, 301–303): `procNFe` gravado, número consumido, sem DANFE.
- App desktop `emissor-nfe` (só homologação da SEFAZ-SP): senha mestra com o banco inteiro cifrado (SQLCipher), botão "Bloquear" e uma instância por vez.
- Cadastro de emitentes no app: CNPJ numérico ou alfanumérico, IE de SP, CRT, endereço com código IBGE, consulta de CNPJ (BrasilAPI) e de CEP (ViaCEP); emitente é desativado e reativado, nunca apagado.
- Certificado A1 por emitente no app, guardado cifrado, com histórico, um ativo por vez e aviso quando vence em 30 dias ou menos.
- "Status da SEFAZ" no app, com o certificado ativo do emitente.
- Emissão de NF-e no app (homologação SP, um item, Simples Nacional): revisão antes do envio, número reservado só na confirmação e nota guardada no banco cifrado antes de ir à SEFAZ.
- Responsável técnico (com CSRT opcional, guardado cifrado), série e próximo número por emitente, destinatários e produtos por emitente no app; nada é apagado, só desativado.
- Tela de notas no app: situação, chave, protocolo e histórico de tentativas; "Corrigir e reenviar" a rejeitada com o mesmo número e "Consultar na SEFAZ" a nota em situação incerta (o app nunca reenvia sozinho).
- Exportação do `procNFe` e do DANFE pelo app, sem sobrescrever arquivos (a denegada exporta só o XML).
- Preço unitário com até 4 casas decimais na NF-e.
- Vários itens por nota no app (de 1 a 990, cada um de um produto cadastrado): a tela de emissão tem linhas de item com o valor de cada uma e o total, a revisão mostra todas as linhas e o IBS e a CBS somados, e o reenvio da rejeitada aceita adicionar, editar e remover linhas.
- DANFE com folhas de continuação: cabeçalho e chave repetidos, "Folha X/Y" em toda folha e descrição longa quebrada em linhas, sem corte.
- Cancelamento de NF-e no app (evento 110111, homologação SP): "Cancelar nota" na nota autorizada, com justificativa de 15 a 255 caracteres e aviso quando a autorização tem mais de 24 horas; o evento assinado fica no banco cifrado antes do envio.
- Nota "Cancelada" na lista (com filtro de situação) e no detalhe, com o histórico dos pedidos de cancelamento; um pedido rejeitado pode ser refeito, e o que fica sem resposta é resolvido com "Consultar na SEFAZ" (o app nunca reenvia sozinho e a emissão de outras notas continua liberada).
- Exportação da nota cancelada: `procNFe`, `procEventoNFe` e o DANFE com a marca "CANCELADA" em todas as folhas.
- Carta de correção (CC-e, evento 110110, homologação SP) no app: "Carta de correção" na nota autorizada, até 20 por nota, com as condições de uso, correção de 15 a 1.000 caracteres e o texto da última carta já no campo (a nova substitui as anteriores); o evento assinado fica no banco cifrado antes do envio.
- Histórico de eventos da nota com cancelamentos e cartas de correção, selo "CC-e" na lista, e "Consultar na SEFAZ" para a carta que ficou sem resposta (enquanto isso a nota não aceita outra carta nem o cancelamento; o app nunca reenvia sozinho).
- Exportação da nota autorizada ou cancelada com o `procEventoNFe` de cada carta de correção registrada (`<chave>-110110-NN-procEventoNFe.xml`).
- Emissão em **Produção** na SEFAZ-SP no app, por emitente: "Ativar Produção" no detalhe do emitente avisa que as notas passam a ter valor fiscal, pede a série e o próximo número de Produção e só ativa com o CNPJ do emitente digitado, sem envio pendente, com certificado válido, responsável técnico e o status da SEFAZ de Produção em operação (cStat 107). "Voltar para Homologação" guarda a numeração de cada ambiente.
- Em Produção, a NF-e, os pedidos e os eventos saem com `tpAmb` 1 e o nome real do destinatário, e o DANFE sai sem "SEM VALOR FISCAL". Consulta, cancelamento e carta de correção de uma nota vão sempre ao ambiente em que ela foi emitida; o reenvio da rejeitada só sai com o emitente nesse ambiente.
- Selo "Produção" no cabeçalho (sem a faixa "MODO TESTE") e na lista de emitentes; a revisão e os diálogos de cancelamento e de carta de correção dizem para qual ambiente vão; a lista de notas abre no ambiente do emitente, tem filtro do outro e marca as notas de teste com o selo "Homologação".
- Roteiro manual de Produção (`docs/roteiro-app-producao-sp.md`), executado pela pessoa responsável.
- Pasta das notas no app: o XML e o DANFE de cada nota autorizada, denegada ou cancelada (com os eventos de cancelamento e de carta de correção) são gravados sozinhos em `Documentos\NF-e\<RAZÃO - CNPJ>\<AAAA-MM>\`, com as notas de teste à parte, em `Homologação\`. Um arquivo já existente com outro conteúdo nunca é sobrescrito, e uma falha na gravação vira aviso, sem desfazer a nota.
- Tela "Configurações" com a pasta raiz das notas (escolher, voltar ao padrão e abrir); "Abrir pasta" e "Gravar as que faltam na pasta" na tela Notas e "Abrir pasta" no detalhe da nota.
- Busca de destinatário (nome ou CPF/CNPJ) e de produto (código ou descrição) na emissão, sem diferenciar acentos nem maiúsculas, no lugar das listas com todos os cadastros. "Cadastrar novo destinatário" e "Cadastrar novo produto…" salvam e já deixam o novo escolhido.
- Campo de busca e páginas de 25 nas telas Destinatários e Produtos.
- "Emitir outra para este destinatário" no detalhe da nota autorizada.
- Consulta automática do CNPJ ao sair do campo (com o nome ainda vazio) e do CEP, no cadastro do emitente e do destinatário; a consulta do CNPJ mostra a situação na Receita quando não é "Ativa" e sugere o CRT do emitente novo (MEI, Simples Nacional ou regime normal).
- "Não sei o CEP" no cadastro do emitente e do destinatário: busca o CEP pela cidade e pelo nome da rua no ViaCEP e, ao escolher a rua, preenche o endereço.
- IBS e CBS de 2027 do Simples Nacional (NT 2026.005): a NF-e sai com o grupo `gTribSN` (alíquotas efetivas do IBS e da CBS no item e nos totais) e o código de atividade `cAtivSN` de cada produto. Em Produção, as regras de 2027 valem para a nota com data de emissão a partir de 01/01/2027 00:00 (horário de Brasília), inclusive no "Corrigir e reenviar" de uma rejeitada de 2026; em Homologação, já valem agora, para testar antes da virada.
- Alíquotas efetivas do IBS e da CBS no Simples no cadastro do emitente (da apuração do DAS, de 0 a 100 com até 4 casas), com a data da última mudança no detalhe. Sem as duas, a emissão com as regras de 2027 é recusada antes de reservar número.
- "Atividade no Simples" (cAtivSN 01, 02, 03, 04 ou 90) no cadastro do produto; os produtos já cadastrados ficam com 01 (revenda).
- A revisão da nota com as regras de 2027 mostra "IBS no Simples" e "CBS no Simples" com as alíquotas e avisa, sem bloquear, quando as alíquotas foram alteradas num mês anterior ao da emissão.
- DANFE da nota do Simples de 2027 com "IBS SN" no item e "VALOR DO IBS (SIMPLES NACIONAL)" nos totais, e a CBS do `gTribSN`.
- Em Produção, a emissão a partir de 01/01/2029 (horário de Brasília) é recusada até o app ter as regras do IBS/CBS de 2029.
- Tributação no cadastro do produto: origem, CFOP para dentro e para fora de SP e o ICMS do regime do emitente. No Simples, o CSOSN (101, 102, 103, 300 ou 400). No Regime Normal, o CST (00, 20, 40, 41, 50, 51 ou 90), com a alíquota, a redução da base e o diferimento que o CST pede. Também o `cBenef` e o IBS/CBS (CST 000, 200 com a redução da alíquota, ou 410, com o `cClassTrib`). Os produtos já cadastrados ficam com origem 0, CFOP 5102/6102, CSOSN 102 e IBS/CBS 000/000001, e a nota sai como antes.
- Emissão com CRT 3 (Regime Normal): o ICMS de cada item (`ICMS00`, `ICMS20`, `ICMS40`, `ICMS51` e `ICMS90`) e os totais de base e ICMS. O IBS e a CBS saem no regime regular de 2027, com a base sem o ICMS. Em Produção, o Regime Normal só emite a partir de 01/01/2027; em Homologação, já emite.
- CSOSN 101 com o crédito do ICMS: "Percentual de crédito do ICMS no Simples" no cadastro do emitente, com a data da última mudança; o item sai em `ICMSSN101`, e as informações complementares ganham a frase do crédito. Sem o percentual, a nota com item 101 é recusada antes de reservar número, e a revisão avisa quando ele mudou num mês anterior ao da nota.
- Venda para fora de SP: o destinatário pode ser de qualquer UF, com a IE no formato da UF dele, e a nota sai com `idDest` 2 e o CFOP interestadual do produto. No Regime Normal, a alíquota do ICMS passa a ser 4% (importado), 7% ou 12% pela UF de destino.
- CFOP em cada linha da emissão: vem do produto para o destino e pode ser trocado por outro de 5 (dentro de SP) ou 6 (fora). O CFOP fica guardado na nota e vale no "Corrigir e reenviar".
- A revisão mostra o CFOP, o CST ou CSOSN e, no Regime Normal, a base e o ICMS de cada item, os totais do ICMS, o crédito do Simples e o item imune do IBS/CBS fora da soma.
- "Informações complementares" na tela Emitir: um texto livre de até 4.500 caracteres (pedido, entrega, dados bancários) que vai no `infCpl` da nota, depois da menção do Simples e da frase do crédito, e aparece no DANFE e na revisão. As quebras de linha viram espaço, e o texto com caractere que a SEFAZ recusa (como aspas curvas ou €) é barrado junto do campo, antes de reservar o número. O "Corrigir e reenviar" abre o texto guardado na nota.
- Opção "Emitir sem IBS/CBS durante a dispensa do Simples Nacional" no cadastro do emitente com CRT 1, desligada por padrão. Ligada, a nota com data de emissão até 31/12/2026 (horário de Brasília) sai sem os grupos `IBSCBS`, `IBSCBSTot` e `cAtivSN`, em Produção e em Homologação, sem exigir as alíquotas efetivas e sem recusar o produto com IBS/CBS 200. A partir de 01/01/2027 00:00 a opção deixa de valer sozinha e a nota volta a sair com o IBS/CBS. A revisão mostra "IBS/CBS: não informado (dispensa do Simples Nacional)", o DANFE sai com os campos de IBS, CBS e IS vazios, e o detalhe do emitente diz se a opção está ligada.
- "Copiar" no detalhe da nota autorizada, cancelada, denegada ou rejeitada sem reenvio: a tela Emitir abre com o destinatário, as linhas (quantidade, preço e CFOP), a natureza, o pagamento, "Venda a consumidor final" e as informações complementares da nota, numa emissão nova com o próximo número. Pergunta antes de substituir a tela Emitir preenchida e avisa quando a nota copiada é de outro ambiente.
- "Copiar" na tela Produtos: abre "Novo produto (cópia de …)" com todos os campos do produto, menos o código.
- Busca na tela Notas por nome do destinatário (sem acento), número ou chave de acesso (também a de uma tentativa anterior), e filtro "Mês" pela data de emissão em Brasília, junto do filtro de situação.
- Botões "Copiar" ao lado da chave de acesso e do protocolo no detalhe da nota.
- Atalhos na tela Emitir: Ctrl+I (⌘+I no macOS) adiciona um item e Ctrl+Enter (⌘+Enter) revisa.
- Instaladores do app: MSI no Windows (com o `xmllint` embutido, sem precisar instalar nada à parte), DMG no macOS (Apple Silicon e Intel) e AppImage e DEB no Linux, publicados nas Releases do GitHub a cada versão.
- Atualização automática: ao abrir, o app avisa quando há versão nova; "Atualizar agora" baixa, confere a assinatura, instala e abre de novo, mantendo os dados. Configurações ganhou "Versão e atualizações". A atualização espera terminar a operação na SEFAZ em andamento, e nenhuma começa durante a instalação.

### Changed
- O `CRT` do XML passa a ser o do emitente, no lugar do 1 fixo. Com CRT 2 ou 4, a emissão é recusada com "o app emite só como Simples Nacional (CRT 1) ou Regime Normal (CRT 3)", e o cadastro do emitente avisa junto do campo, sem impedir de salvar.
- No Regime Normal, a venda a consumidor final não contribuinte de outra UF é recusada até o app ter o DIFAL; no Simples, o item com IBS/CBS 200 é recusado até a regra do grupo do Simples ficar clara.
- A revisão deixa de mostrar o texto fixo "CSOSN 102 … CFOP 5102".
- CLI `nfe-poc`: o `cst` do `[ibs_cbs]` aceita só 000 e 410 (o 200 é recusado, porque a CLI não tem a redução da alíquota), e o `c_class_trib` tem de começar pelo CST. Com o 410, o item sai sem o `gIBSCBS`. Com o padrão (000/000001), a nota é a mesma.
- O aplicativo passa a se chamar FCN Emissor NF-e (janela, tela da senha, menu e aviso de "já aberto"), e o repositório passa a ser `felipecaninnovaes/fcn-emissor-nfe`. A pasta e os arquivos de dados continuam os mesmos: a senha mestra, o banco e o cofre abrem como antes.
- Nos diálogos de cadastro, Enter salva, Esc e "Cancelar" perguntam antes de descartar o que foi digitado, o erro aparece embaixo do campo, com o foco nele, e CPF, CNPJ, CEP e telefone são formatados ao sair do campo.
- Os produtos passam a aparecer em ordem de código (antes, de descrição).
- No cadastro do emitente e do destinatário, o município é um campo só, que busca por nome ou código na tabela do IBGE (DTB 2025) e mostra "Nome/UF" abaixo dele. Ao salvar, o nome gravado é o oficial da tabela, e código fora dela é recusado; cadastros já gravados mantêm o nome até serem editados e salvos.
- O diálogo "Ativar Produção" passa a pedir que a pasta das notas seja copiada para fora do computador, no lugar de exportar cada nota.
- IBS e CBS calculados e arredondados em cada item; os totais da nota são a soma dos itens.
- As notas já gravadas no app passam a guardar o formulário como lista de itens (migração automática na abertura do cofre).
- DANFE no leiaute do MOC (Anexo II) e da NT 2026.010 (DANFE da Reforma Tributária), no lugar do DANFE simples:
  - canhoto na 1ª folha;
  - emitente com endereço completo e o código do regime tributário;
  - tipo da nota (entrada ou saída);
  - destinatário completo;
  - os três blocos de totais da NT (produtos e nota; ICMS e IPI; IBS, CBS e IS);
  - transportador e volumes;
  - itens com CST/CSOSN, bases, alíquotas e valores de ICMS, IBS, CBS, IS e IPI;
  - informações complementares e reservado ao fisco, que continuam na folha seguinte se não couberem.

  O acabamento segue o modelo da NT: quadros com moldura e título em negrito, linhas sem buracos e, nos itens, rótulo e valor ligados por pontilhado.

  Valores, CNPJ, CPF, CEP, datas e número da nota saem formatados, e nada é cortado. Vale para a CLI e para a exportação do app, inclusive de notas antigas.
- Série e próximo número passam a ser guardados por emitente e ambiente; a numeração atual vira a de Homologação, e as notas já gravadas ficam marcadas como de Homologação (migração automática na abertura do cofre). O mesmo número pode existir nos dois ambientes.
- A auditoria e o log da emissão, das consultas, dos eventos e do "Status da SEFAZ" passam a registrar o ambiente.
- A NF-e leva em `infAdic/infCpl` a menção "DOCUMENTO EMITIDO POR ME OU EPP OPTANTE PELO SIMPLES NACIONAL; NÃO GERA DIREITO A CRÉDITO FISCAL DE IPI".

### Fixed
- NF-e com forma de pagamento 90 (sem pagamento) sai com `vPag` 0,00 e sem `indPag`, como a SEFAZ exige.
- NF-e com cartão de crédito, de débito ou PIX sai com o grupo `card` (`tpIntegra` 2); sem ele a SEFAZ rejeitava com cStat 391.
- App: o botão "Desativar" da lista de produtos aparecia cortado como "..."; a coluna de ações agora cabe os três botões, e nenhuma linha de cadastro corta botões com reticências.
- App: os botões do rodapé dos diálogos (detalhe da nota e do emitente) não quebram mais o rótulo em duas linhas; ficam todos da mesma altura, e em janela estreita o grupo "Abrir pasta / Exportar / Fechar" desce junto.

<!-- Seções possíveis: Added, Changed, Deprecated, Removed, Fixed, Security -->
