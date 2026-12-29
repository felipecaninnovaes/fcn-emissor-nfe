// Exportar e importar empresas entre computadores e conferir a numeração do emitente importado
// (spec 0021). O seletor de arquivos, a cifragem e o pacote decifrado ficam no Rust: aqui chegam só
// o nome do arquivo escolhido e a prévia. As senhas saem dos campos assim que são enviadas.

import { $, $$, chamar, documento, esc, invoke, mostrarErro, nomeAmbiente, toast } from "./util.js";
import { erroNoCampo, limparErro, limparErros, marcarErro } from "./formularios.js";
import { carregarEmpresas } from "./empresas.js";

const plural = (n, um, varios) => `${n} ${n === 1 ? um : varios}`;

/**
 * Um envio por vez em cada diálogo: o Enter também envia com o botão travado. `reabilitar` devolve
 * o botão ao estado certo depois do envio.
 */
function aoEnviar(form, botao, enviar, reabilitar = () => (botao.disabled = false)) {
  let enviando = false;
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    if (enviando) return;
    enviando = true;
    botao.disabled = true;
    try {
      await enviar();
    } finally {
      enviando = false;
      reabilitar();
    }
  });
}

/** Erro do Rust: junto do campo, se `mapa` o conhece; senão, no aviso do diálogo. */
function mostrarErroDe(e, mapa, form, aviso) {
  if (!erroNoCampo(e, mapa, form)) {
    mostrarErro(aviso, e);
    aviso.scrollIntoView({ block: "nearest" });
  }
}

// ---------------------------------------------------------------- exportar (R1)

const dlgExportar = $("#dlg-exportar-empresas");
const formExportar = $("#form-exportar-empresas");
const erroExportar = $("#erro-exportar-empresas");
const botaoExportar = $("#exportar-confirmar");

/** Campo do erro no Rust → campo do diálogo (CA2). */
const CAMPOS_EXPORTAR = {
  empresas: "empresas",
  "senha da exportação": "senha",
  "confirmação da senha": "confirmacao",
};

function limparSenhasExportar() {
  $("#exportar-senha").value = "";
  $("#exportar-confirmacao").value = "";
}

$("#exportar-empresas").addEventListener("click", async () => {
  let ativas;
  try {
    ativas = await invoke("listar_empresas", { incluirDesativadas: false });
  } catch (e) {
    return toast(String(e), true);
  }
  formExportar.reset();
  limparErros(formExportar);
  erroExportar.hidden = true;
  // R1: as empresas ativas, todas desmarcadas.
  $("#exportar-empresas-lista").innerHTML = ativas.length
    ? ativas
        .map(
          (e) => `<tr>
            <td><input type="checkbox" name="empresa" value="${e.id}" id="exportar-${e.id}" aria-label="Exportar ${esc(e.razao_social)}"></td>
            <td class="dado"><label for="exportar-${e.id}">${esc(documento(e.cnpj))}</label></td>
            <td>${esc(e.razao_social)}</td>
            <td>${esc(nomeAmbiente(e.ambiente))}</td>
          </tr>`,
        )
        .join("")
    : `<tr><td colspan="4" class="vazio">Nenhum emitente ativo para exportar.</td></tr>`;
  botaoExportar.disabled = !ativas.length;
  dlgExportar.showModal();
  ($('input[name="empresa"]', formExportar) ?? $("[data-cancelar]", formExportar)).focus();
});

$("#exportar-empresas-lista").addEventListener("change", () => limparErro($("#exportar-lista")));

aoEnviar(formExportar, botaoExportar, async () => {
  erroExportar.hidden = true;
  limparErros(formExportar);
  const ids = $$('input[name="empresa"]:checked', formExportar).map((c) => Number(c.value));
  let salvo;
  try {
    salvo = await chamar("exportar_empresas", {
      ids,
      senha: $("#exportar-senha").value,
      confirmacao: $("#exportar-confirmacao").value,
    });
  } catch (e) {
    return mostrarErroDe(e, CAMPOS_EXPORTAR, formExportar, erroExportar);
  }
  // Seletor cancelado: nada foi gravado, e o diálogo continua como estava.
  if (!salvo) return;
  limparSenhasExportar();
  dlgExportar.close();
  toast(`${plural(ids.length, "empresa exportada", "empresas exportadas")}. Guarde a senha da exportação: sem ela, o arquivo não abre.`);
});

$("[data-cancelar]", formExportar).addEventListener("click", () => dlgExportar.close());
dlgExportar.addEventListener("close", limparSenhasExportar);

// ---------------------------------------------------------------- importar (R4, R5)

const dlgImportar = $("#dlg-importar-empresas");
const formImportar = $("#form-importar-empresas");
const erroImportar = $("#erro-importar-empresas");
const botaoImportar = $("#importar-confirmar");

/** Arquivo escolhido: só o índice e o nome; o caminho fica no Rust. */
let arquivo = null;
/** Com a prévia na tela, o pacote decifrado está no Rust até importar ou fechar. */
let comPrevia = false;
let importou = false;

function mostrarEtapa(previa) {
  comPrevia = previa;
  $("#importar-etapa-abrir").hidden = previa;
  $("#importar-etapa-previa").hidden = !previa;
  botaoImportar.textContent = previa ? "Importar" : "Abrir";
}

$("#importar-empresas").addEventListener("click", () => {
  arquivo = null;
  importou = false;
  formImportar.reset();
  limparErros(formImportar);
  erroImportar.hidden = true;
  $("#importar-empresas-arquivo-nome").textContent = "";
  $("#importar-previa").innerHTML = "";
  mostrarEtapa(false);
  dlgImportar.showModal();
  $("#importar-escolher").focus();
});

$("#importar-escolher").addEventListener("click", async () => {
  erroImportar.hidden = true;
  try {
    const escolhido = await invoke("escolher_arquivo_empresas");
    if (!escolhido) return;
    arquivo = escolhido;
    $("#importar-arquivo").value = escolhido.nome;
    limparErro($("#importar-arquivo"));
    $("#importar-senha").focus();
  } catch (e) {
    mostrarErro(erroImportar, e);
  }
});

function desenharPrevia(itens) {
  $("#importar-empresas-arquivo-nome").textContent = `${arquivo.nome}: ${plural(itens.length, "empresa", "empresas")}`;
  // R5: todas marcadas; o operador desmarca as que não quer.
  $("#importar-previa").innerHTML = itens
    .map(
      (i, n) => `<tr>
        <td><input type="checkbox" name="cnpj" value="${esc(i.cnpj)}" id="importar-${n}" checked aria-label="Importar ${esc(i.razaoSocial)}"></td>
        <td class="dado"><label for="importar-${n}">${esc(documento(i.cnpj))}</label></td>
        <td>${esc(i.razaoSocial)}</td>
        <td>${i.ambiente === "producao" ? `<span class="selo producao">Produção</span>` : "Homologação"}</td>
        <td class="dado">${i.produtos}</td>
        <td class="dado">${i.destinatarios}</td>
        <td>${i.jaExiste ? `<span class="selo cce">Já existe</span>` : `<span class="selo autorizada">Nova</span>`}</td>
      </tr>`,
    )
    .join("");
}

async function abrirArquivo() {
  if (!arquivo) {
    marcarErro($("#importar-arquivo"), "Escolha o arquivo da exportação.");
    return $("#importar-escolher").focus();
  }
  const senha = $("#importar-senha");
  let itens;
  try {
    itens = await chamar("abrir_arquivo_empresas", { arquivo: arquivo.id, senha: senha.value });
  } catch (e) {
    return mostrarErroDe(e, { "senha da exportação": "senha" }, formImportar, erroImportar);
  }
  senha.value = "";
  desenharPrevia(itens);
  mostrarEtapa(true);
  $('input[name="cnpj"]', formImportar)?.focus();
}

async function importarMarcadas() {
  const cnpjs = $$('input[name="cnpj"]:checked', formImportar).map((c) => c.value);
  if (!cnpjs.length) return mostrarErro(erroImportar, "Marque pelo menos uma empresa para importar.");
  let importadas;
  try {
    importadas = await chamar("importar_empresas", { cnpjs });
  } catch (e) {
    // R10: nada foi gravado; o arquivo continua aberto para desmarcar a empresa com problema.
    return mostrarErroDe(e, {}, formImportar, erroImportar);
  }
  importou = true;
  dlgImportar.close();
  const novas = importadas.filter((i) => i.criada).length;
  const atualizadas = importadas.length - novas;
  const partes = [
    novas && plural(novas, "nova", "novas"),
    atualizadas && plural(atualizadas, "atualizada", "atualizadas"),
  ].filter(Boolean);
  toast(
    `${plural(importadas.length, "empresa importada", "empresas importadas")}: ${partes.join(" e ")}.${
      novas ? " Confira a numeração das novas antes de emitir." : ""
    }`,
  );
  await carregarEmpresas();
}

aoEnviar(formImportar, botaoImportar, async () => {
  erroImportar.hidden = true;
  limparErros(formImportar);
  await (comPrevia ? importarMarcadas() : abrirArquivo());
});

$("[data-cancelar]", formImportar).addEventListener("click", () => dlgImportar.close());
dlgImportar.addEventListener("close", () => {
  $("#importar-senha").value = "";
  // Fechado sem importar: o pacote decifrado sai do Rust.
  if (comPrevia && !importou) invoke("cancelar_importacao_empresas").catch(() => {});
  mostrarEtapa(false);
});

// ---------------------------------------------------------------- conferir a numeração (R7, R8)

const dlgConferir = $("#dlg-conferir");
const formConferir = $("#form-conferir");
const erroConferir = $("#erro-conferir");
const botaoConferir = $("#conferir-confirmar");

const normalizarCnpj = (texto) => texto.replace(/[^0-9a-z]/gi, "").toUpperCase();

/** Emitente do diálogo e o que fazer depois de conferir. */
let conferindo = null;
let aoConferir = () => {};

function emProducao() {
  return conferindo?.ambiente === "producao";
}

function atualizarBotaoConferir() {
  botaoConferir.disabled = emProducao() && normalizarCnpj($("#conferir-cnpj").value) !== normalizarCnpj(conferindo.cnpj);
}

/**
 * "Conferir numeração…" do detalhe do emitente: a série e o próximo número do ambiente atual,
 * preenchidos com os gravados (os do arquivo) e editáveis. Em Produção, também o CNPJ digitado.
 */
export async function abrirConferencia(empresa, depois) {
  const n = await invoke("numeracao", { empresaId: empresa.id });
  conferindo = empresa;
  aoConferir = depois;
  formConferir.reset();
  limparErros(formConferir);
  erroConferir.hidden = true;
  $("#conferir-emitente").textContent = `${empresa.razao_social} — CNPJ ${documento(empresa.cnpj)}`;
  $("#conferir-serie").value = n.serie;
  $("#conferir-proximo").value = n.proximoNumero;
  $("#conferir-ambiente").textContent = `Numeração de ${nomeAmbiente(empresa.ambiente)}, o ambiente atual do emitente.`;
  $("#conferir-bloco-producao").hidden = !emProducao();
  $("#conferir-cnpj-esperado").textContent = documento(empresa.cnpj);
  botaoConferir.textContent = "Conferir numeração";
  atualizarBotaoConferir();
  dlgConferir.showModal();
  $("#conferir-proximo").focus();
}

$("#conferir-cnpj").addEventListener("input", atualizarBotaoConferir);

aoEnviar(formConferir, botaoConferir, async () => {
  erroConferir.hidden = true;
  limparErros(formConferir);
  const serie = $("#conferir-serie").value.trim();
  const proximo = $("#conferir-proximo").value.trim();
  if (!/^\d+$/.test(serie)) return marcarErro($("#conferir-serie"), "Informe a série com números.");
  if (!/^\d+$/.test(proximo)) return marcarErro($("#conferir-proximo"), "Informe o próximo número com números.");
  if (emProducao()) botaoConferir.textContent = "Consultando a SEFAZ de Produção…";
  try {
    await chamar("conferir_numeracao", {
      empresaId: conferindo.id,
      serie: Number(serie),
      proximoNumero: Number(proximo),
      cnpj: emProducao() ? $("#conferir-cnpj").value : "",
    });
  } catch (e) {
    mostrarErroDe(e, { série: "serie", "próximo número": "proximoNumero" }, formConferir, erroConferir);
    return;
  } finally {
    botaoConferir.textContent = "Conferir numeração";
  }
  dlgConferir.close();
  toast("Numeração conferida: a emissão deste emitente está liberada.");
  Promise.resolve().then(aoConferir).catch((e) => toast(String(e), true));
}, atualizarBotaoConferir);

$("[data-cancelar]", formConferir).addEventListener("click", () => dlgConferir.close());
dlgConferir.addEventListener("close", () => {
  $("#conferir-cnpj").value = "";
  conferindo = null;
});
