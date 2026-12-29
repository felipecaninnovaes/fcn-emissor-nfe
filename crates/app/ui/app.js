// Interface do Emissor de NF-e: liga as telas de index.html aos comandos Tauri (src/comandos.rs).
// Sem bundler: módulos ES puros em js/, um por tela ou assunto (como no app do Emissor de NFS-e).
// Argumentos de primeiro nível dos comandos vão em camelCase (convenção do Tauri).

import { $, invoke, mostrarErro } from "./js/util.js";
import { iniciarTrava } from "./js/trava.js";
import "./js/navegacao.js";
import "./js/empresas.js";
import "./js/detalhe.js";
import "./js/transferencia.js";
import "./js/cadastros.js";
import "./js/emitir.js";
import "./js/notas.js";
import "./js/configuracoes.js";
import "./js/atualizacao.js";

invoke("versao_app")
  .then((v) => {
    $("#versao-app").textContent = v;
    $("#config-versao").textContent = v;
  })
  .catch(() => {});

iniciarTrava().catch((e) => mostrarErro($("#erro-trava"), e));
