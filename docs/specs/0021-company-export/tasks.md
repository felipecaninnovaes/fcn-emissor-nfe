# 0021 — Tarefas

Cada tarefa é um commit, termina com `just check` verde e tem um teste que a prova. A ADR 0015 entra antes da T1, pelo `/adr`.

- [x] **T1** — Formato `.nfeemp`: escrita, leitura e erros
  - Requisitos: R3, R4
  - Arquivos: `crates/nfe-db/src/pacote.rs` (novo), `crates/nfe-db/src/lib.rs`
  - Teste:
    - `pacote::testes::ca3_identificador_e_nada_em_claro`, `ca3_nao_abre_com_outra_senha`;
    - `ca4_senha_curta`, `ca4_senha_previsivel`;
    - `ca5_senha_errada`, `ca5_byte_trocado_no_cabecalho`, `ca5_byte_trocado_no_conteudo`, `ca5_outro_identificador`, `ca5_versao_maior`, `ca5_vazio`, `ca5_acima_de_50_mb`.

    O pacote dos testes é um `Pacote` mínimo montado à mão.
  - Verificar: `just test -p nfe-db pacote`

- [x] **T2** — Conteúdo do pacote e exportação pelo banco
  - Requisitos: R2
  - Arquivos: `crates/nfe-db/src/pacote.rs` (`texto_e4`, conversões para formulário), `crates/nfe-db/src/transferencia.rs` (novo; `Banco::pacote_de`), `crates/nfe-db/src/lib.rs`, `crates/nfe-db/tests/transferencia.rs` (novo)
  - Teste:
    - unitários `pacote::testes::texto_e4_ida_e_volta` e `produto_ida_e_volta_com_toda_a_tributacao`;
    - `transferencia::ca1_exporta_emitente_produtos_destinatarios_e_numeracao`;
    - `transferencia::exporta_so_ativas`.
  - Verificar: `just test -p nfe-db transferencia`

- [x] **T3** — Marca de conferência, prévia e importação de empresa nova
  - Requisitos: R5, R6
  - Arquivos: `crates/nfe-db/migrations/0016_conferir_numeracao.sql`, `crates/nfe-db/src/empresas.rs` (campo, `inserir_empresa_em`), `crates/nfe-db/src/destinatarios.rs` (`inserir_destinatario_em`), `crates/nfe-db/src/notas.rs` (`reservar_numero`), `crates/nfe-db/src/transferencia.rs` (`previa_importacao`, `importar_empresas` para empresa nova), `crates/nfe-db/tests/transferencia.rs`
  - Teste:
    - `ca6_previa_nova_e_ja_existe`;
    - `ca7_reserva_recusada_com_a_marca`;
    - `ca10_entra_em_producao_e_marcada`;
    - `importa_nova_com_situacao_e_numeracao_de_cada_ambiente`;
    - `previa_recusa_cnpj_repetido_e_pacote_vazio`.

    Os testes atuais de `empresas.rs`, `destinatarios.rs` e `migracoes_imutaveis` passam sem mudar.
  - Verificar: `just test -p nfe-db`

- [x] **T4** — Importação de empresa que já existe
  - Requisitos: R9, R10 (repetição)
  - Arquivos: `crates/nfe-db/src/empresas.rs` (`atualizar_empresa_tx`), `crates/nfe-db/src/produtos.rs` (`atualizar_produto_em`), `crates/nfe-db/src/destinatarios.rs` (`atualizar_destinatario_em`), `crates/nfe-db/src/transferencia.rs`, `crates/nfe-db/tests/transferencia.rs`
  - Teste:
    - `ca11_mantem_ambiente_numeracao_e_produto_que_so_existe_no_destino`;
    - `ca12_desativada_volta_ativa_com_as_notas`;
    - `ca14_importar_duas_vezes_nao_duplica`.

    Os testes atuais de `produtos.rs` passam sem mudar.
  - Verificar: `just test -p nfe-db`

- [x] **T5** — Tudo ou nada e mensagens por empresa e item
  - Requisitos: R10, R11 (auditoria da importação)
  - Arquivos: `crates/nfe-db/src/transferencia.rs`, `crates/nfe-db/tests/transferencia.rs`
  - Teste:
    - `ca13_ncm_invalido_na_segunda_desfaz_tudo`;
    - `codigo_repetido_dentro_da_empresa`;
    - `destinatario_invalido_cita_o_documento`;
    - `audita_empresa_importada_com_as_contagens`;
    - `desempenho_5_empresas_10_mil_produtos` (`#[ignore]`).
  - Verificar: `just test -p nfe-db transferencia`

- [x] **T6** — Conferência da numeração no banco
  - Requisitos: R7, R11 (auditoria da conferência)
  - Arquivos: `crates/nfe-db/src/transferencia.rs` (`conferir_numeracao_importada`), `crates/nfe-db/tests/transferencia.rs`
  - Teste:
    - `ca8_conferir_grava_e_tira_a_marca`;
    - `ca9_alterar_numeracao_mantem_a_marca`;
    - `conferir_recusa_numero_menor_que_o_do_arquivo`;
    - `conferir_sem_marca_recusa`.
  - Verificar: `just test -p nfe-db transferencia`

- [x] **T7** — Serviço do app: exportar, abrir e importar
  - Requisitos: R1, R3, R4, R5, R6, R10, R11
  - Arquivos: `crates/app/src/servicos/transferencia.rs` (novo), `crates/app/src/servicos/mod.rs`, `crates/app/src/estado.rs` (`pacote_aberto`), `crates/app/src/servicos/cofre.rs` (limpa no bloqueio), `crates/app/src/servicos/notas.rs` (motivo da marca), `crates/app/tests/transferencia.rs` (novo)
  - Teste:
    - `ca2_sem_empresa_ou_confirmacao_diferente_nao_chama_o_destino`;
    - `ca3_arquivo_gravado_nao_abre_com_a_senha_mestra`;
    - `ca5_cada_erro_e_o_banco_nao_muda`;
    - `ca6_previa_pelo_servico`;
    - `ca7_revisar_recusado_e_status_liberado`;
    - `ca15_auditoria_e_log_sem_a_senha`;
    - `empresa_ocupada_recusa_a_importacao`;
    - `bloquear_limpa_o_pacote_aberto`.
  - Verificar: `just test -p emissor-nfe transferencia`

- [x] **T8** — Conferência da numeração no app, com as travas de Produção
  - Requisitos: R7, R8, R11
  - Arquivos: `crates/app/src/servicos/ambiente.rs` (`exigir_producao` extraída de `ativar_producao_em`), `crates/app/src/servicos/transferencia.rs` (`conferir_numeracao`), `crates/app/tests/transferencia.rs`
  - Teste:
    - `ca8_conferir_libera_a_emissao`;
    - `ca9_numeracao_pelo_cadastro_nao_libera`;
    - `ca10_producao_sem_certificado`, `ca10_cnpj_errado`, `ca10_sem_responsavel` e `ca10_status_diferente_de_107`, que mantêm a marca, com o motivo;
    - `ca10_producao_com_107_libera`.

    Os testes de `app/tests/ambiente.rs` e `producao.rs` passam sem mudar.
  - Verificar: `just test -p emissor-nfe`

- [x] **T9** — Comandos e interface
  - Requisitos: R1, R4, R5, R7
  - Arquivos: `crates/app/src/comandos.rs`, `crates/app/src/main.rs`, `crates/app/ui/index.html`, `crates/app/ui/js/transferencia.js` (novo), `crates/app/ui/js/empresas.js`, `crates/app/ui/estilo.css`
  - Teste: os testes de serviço da T7 e da T8 cobrem a lógica. A interface tem os passos novos do roteiro (T10).
  - Verificar: `just check` e `just build`; abrir o app em desenvolvimento e exportar e importar com o banco de teste

- [x] **T10** — Documentação
  - Requisitos: R12
  - Arquivos: `CHANGELOG.md` (`[Unreleased]`), `docs/architecture.md` (formato `.nfeemp`, fluxo da importação e marca de conferência), `docs/roteiro-app-homologacao-sp.md` (passos 90 a 96: exportar, importar num cofre novo, prévia, emissão recusada, conferir, importar de novo; Produção só no roteiro de Produção), `docs/specs/README.md` (índice), `docs/specs/0021-company-export/spec.md` (status `implementada` e histórico)
  - Teste: não se aplica (documentação)
  - Verificar: `just check`

## Notas de desvio
<!-- T#: o que mudou em relação ao plano e por quê -->
- T1: além dos testes da lista, `ca5_byte_trocado_no_sha`, `ca5_truncado`, `cabecalho_com_custo_forjado` e `conteudo_que_nao_e_pacote` (JSON inválido sai como `ErroPacote::Conteudo`, sem o conteúdo na mensagem).
- T2: `pacote_de` recusa a lista vazia e ignora o id repetido; o teste `empresa_e_destinatario_ida_e_volta` cobre as outras duas conversões.
- T3: a importação de empresa que já existe fica recusada até a T4. `inserir_empresa_em` não audita (o cadastro audita `empresa_cadastrada`, a importação `empresa_importada`); `id_pelo_cnpj` é usada pela prévia e pela importação.
- T4: sem data no arquivo e com a alíquota informada, a data das alíquotas é a da importação. Na empresa que já existe, a situação de cada item vem do arquivo (sem registro próprio de desativação na auditoria; fica o `produto_editado`/`destinatario_editado`).
- T5: o comportamento entrou com a T3 (validação antes da transação); a T5 só acrescenta os testes. O de desempenho levou 2,3 s em debug.
- T6: em Produção, o banco também recusa a conferência sem o `cStat` 107 (defesa; as outras travas ficam no serviço, T8). Devolve a `Empresa` atualizada.
- T7: o `ca15_auditoria_e_log_sem_a_senha` ficou em `app/tests/fluxo_transferencia.rs`, porque o log é global no processo. As mensagens de senha do `ErroPacote` passaram a "senha da exportação: motivo", o formato campo: motivo da interface. Com erro na importação, o pacote aberto fica (o operador pode desmarcar a empresa inválida e tentar de novo); com sucesso, cancelar ou bloquear, sai.
- T8: `exigir_producao` não inclui a confirmação do CNPJ: na ativação, a numeração e o envio sem resposta vêm entre o CNPJ e o responsável técnico, e a ordem das recusas ficou a mesma. `cnpj_confere` virou `pub(crate)` e cada um confere o CNPJ antes. As mensagens da conferência terminam em "a numeração não foi conferida".
- T9: o diálogo "Conferir numeração" ficou em `js/transferencia.js` (`abrirConferencia`), chamado pelo detalhe do emitente (`js/detalhe.js`), onde ficam a numeração e o ambiente; `js/empresas.js` só ganhou o selo. `exportar_empresas` usa `blocking_save_file` dentro do `destino`, que é síncrono. A interface foi conferida no navegador com um `invoke` simulado (erros junto do campo, prévia, cancelar, conferência em Produção e em Homologação); a janela do Tauri com o banco de teste fica para os passos 90 a 96 do roteiro.
- T10: o roteiro de Produção não foi mexido; a conferência em Produção (CA10) fica coberta pelos testes de serviço e entra no roteiro de Produção quando ele for executado.
