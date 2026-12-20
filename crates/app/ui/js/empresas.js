// Emitentes: lista, cadastro, consultas de CNPJ/CEP, desativar e reativar (spec 0002, R5, R6, R8).

import { $, chamar, decimalE4, esc, invoke, mostrarErro, toast, data } from "./util.js";
import { abrirDialogo, aplicarMascara } from "./formularios.js";
import { copiarSeVeio, ligarBuscaCep, ligarConsultaCep, ligarConsultaCnpj } from "./consultas.js";
import { ligarCampoMunicipio } from "./componentes.js";
import { quandoEntrar } from "./trava.js";

/** Lista exibida: cada item é a empresa com `certificado` (situação do ativo) ou null. */
let empresas = [];
/** Empresa em edição; null para um novo emitente. */
let editando = null;

quandoEntrar(carregarEmpresas);
$("#mostrar-desativadas").addEventListener("change", carregarEmpresas);

export async function carregarEmpresas() {
  empresas = await invoke("listar_empresas", { incluirDesativadas: $("#mostrar-desativadas").checked });
  renderizar();
  document.dispatchEvent(new CustomEvent("empresas-atualizadas"));
}

function formatarCnpj(c) {
  return c.length === 14 ? `${c.slice(0, 2)}.${c.slice(2, 5)}.${c.slice(5, 8)}/${c.slice(8, 12)}-${c.slice(12)}` : c;
}

/** Validade em uma linha; carimbo quando vence em até 30 dias (R8). */
export function celulaCertificado(c) {
  if (!c) return `<span class="selo rejeitada">Sem certificado</span>`;
  const d = c.dias_para_vencer;
  const carimbo = c.vencido
    ? `<span class="selo rejeitada">Vencido</span>`
    : c.aviso_vencimento
      ? `<span class="selo incerta">vence em ${d} ${d === 1 ? "dia" : "dias"}</span>`
      : "";
  return `<span class="dado">${esc(data(c.valido_ate))}</span> ${carimbo}`;
}

function renderizar() {
  const corpo = $("#lista-empresas");
  if (!empresas.length) {
    corpo.innerHTML = `<tr><td colspan="4" class="vazio">Nenhum emitente cadastrado.
      <button type="button" class="botao pequeno" data-acao="novo">Novo emitente</button></td></tr>`;
    return;
  }
  corpo.innerHTML = empresas
    .map((e, i) => {
      const acoes = e.ativa
        ? `<button type="button" class="botao pequeno" data-acao="detalhe" data-i="${i}">Abrir</button>
           <button type="button" class="botao pequeno" data-acao="editar" data-i="${i}">Editar</button>`
        : `<button type="button" class="botao pequeno" data-acao="reativar" data-i="${i}">Reativar</button>`;
      return `<tr>
        <td class="dado">${esc(formatarCnpj(e.cnpj))}</td>
        <td>${esc(e.razao_social)}${e.ativa ? "" : ` <span class="selo cancelada">Desativado</span>`}${
          e.ambiente === "producao" ? ` <span class="selo producao">Produção</span>` : ""
        }${
          e.conferir_numeracao
            ? ` <span class="selo incerta" title="Importado de outra máquina: abra o emitente e confira a numeração antes de emitir">Conferir numeração</span>`
            : ""
        }</td>
        <td title="${esc(e.certificado ? `Titular: ${e.certificado.titular}` : "Importe o certificado A1")}">${celulaCertificado(e.certificado)}</td>
        <td><div class="acoes-linha">${acoes}</div></td>
      </tr>`;
    })
    .join("");
}

$("#lista-empresas").addEventListener("click", async (ev) => {
  const b = ev.target.closest("button[data-acao]");
  if (!b) return;
  const e = empresas[Number(b.dataset.i)];
  try {
    if (b.dataset.acao === "novo") abrirFormulario(null);
    else if (b.dataset.acao === "editar") abrirFormulario(e);
    else if (b.dataset.acao === "detalhe") document.dispatchEvent(new CustomEvent("abrir-empresa", { detail: e.id }));
    else if (b.dataset.acao === "reativar") {
      await chamar("reativar_empresa", { id: e.id });
      toast("Emitente reativado.");
      await carregarEmpresas();
    }
  } catch (erro) {
    toast(String(erro), true);
  }
});

$("#nova-empresa").addEventListener("click", () => abrirFormulario(null));

const form = $("#form-empresa");
const campo = (nome) => form.elements.namedItem(nome);

export function abrirFormulario(e) {
  editando = e;
  form.reset();
  $("#erro-empresa").hidden = true;
  $("#aviso-empresa").hidden = true;
  $("#titulo-empresa").textContent = e ? "Editar emitente" : "Novo emitente";
  $("#empresa-ambiente").textContent =
    e?.ambiente === "producao" ? "Produção (notas com valor fiscal)" : "Homologação (testes, sem valor fiscal)";
  campo("cnpj").readOnly = !!e;
  $("#consultar-cnpj").hidden = !!e;
  $("#empresa-cnpj-ajuda").hidden = !!e;
  reiniciarConsultaCnpj();
  $("#empresa-municipio-troca").hidden = true;
  if (e) {
    const valores = {
      cnpj: formatarCnpj(e.cnpj),
      razaoSocial: e.razao_social,
      nomeFantasia: e.nome_fantasia ?? "",
      ie: e.ie,
      crt: String(e.crt),
      cep: e.endereco.cep,
      logradouro: e.endereco.logradouro,
      numero: e.endereco.numero,
      complemento: e.endereco.complemento ?? "",
      bairro: e.endereco.bairro,
      codigoMunicipio: e.endereco.codigo_municipio,
      uf: e.endereco.uf,
      telefone: e.telefone ?? "",
      email: e.email ?? "",
      aliquotaIbsSimples: aliquotaEmTexto(e.p_ibs_sn_e4),
      aliquotaCbsSimples: aliquotaEmTexto(e.p_cbs_sn_e4),
      creditoIcmsSimples: aliquotaEmTexto(e.p_cred_sn_e4),
    };
    for (const [k, v] of Object.entries(valores)) campo(k).value = v;
    campo("dispensaIbsCbsSimples").checked = !!e.dispensa_ibs_cbs_sn;
    for (const nome of ["cep", "telefone"]) aplicarMascara(campo(nome));
  }
  mostrarMunicipio(e?.endereco.municipio);
  avisarCrt();
  mostrarDispensa();
  abrirDialogo($("#dlg-empresa"), { erro: $("#erro-empresa"), mapa: CAMPOS_EMPRESA, salvar: salvarEmpresa });
}

/** Alíquota gravada (décimos de milésimo de ponto percentual) no campo: 32500 → "3,25"; vazia → "". */
export function aliquotaEmTexto(e4) {
  return e4 === null || e4 === undefined ? "" : decimalE4(e4).replace(/\./g, "");
}

/** Nome do campo nos erros do Rust (`ErroCadastro`) → campo do formulário (spec 0010, R15). */
const CAMPOS_EMPRESA = {
  CNPJ: "cnpj",
  "razão social": "razaoSocial",
  "nome fantasia": "nomeFantasia",
  IE: "ie",
  CRT: "crt",
  CEP: "cep",
  logradouro: "logradouro",
  número: "numero",
  complemento: "complemento",
  bairro: "bairro",
  "código do município (IBGE)": "codigoMunicipio",
  UF: "uf",
  telefone: "telefone",
  "e-mail": "email",
  "alíquota efetiva do IBS no Simples": "aliquotaIbsSimples",
  "alíquota efetiva da CBS no Simples": "aliquotaCbsSimples",
  "percentual de crédito do ICMS no Simples": "creditoIcmsSimples",
};

/** Avisos do CRT vindos do Rust (spec 0013, R13); sem a lista, os de 2 e 4. */
let avisosCrt = { 2: "o app ainda não emite com este CRT", 4: "o app ainda não emite com este CRT" };
/** Fim da dispensa do Simples no app, vindo do Rust (spec 0015, R2). */
let dispensaSimples = null;
invoke("opcoes_emissao")
  .then((o) => {
    avisosCrt = Object.fromEntries(o.crts.filter((c) => c.aviso).map((c) => [c.codigo, c.aviso]));
    dispensaSimples = o.dispensaSimples;
    avisarCrt();
    mostrarDispensa();
  })
  .catch(() => {});

/**
 * A opção da dispensa só aparece com CRT 1; escondida, continua gravada como está (spec 0015, R1).
 * A dica diz até quando a dispensa vale no app ou que ela terminou.
 */
function mostrarDispensa() {
  $("#empresa-dispensa-bloco").hidden = campo("crt").value !== "1";
  const ajuda = $("#empresa-dispensa-ajuda");
  if (!dispensaSimples) {
    ajuda.textContent = "Sem o grupo IBS/CBS na nota. A decisão é da contabilidade.";
  } else if (Date.now() >= Date.parse(dispensaSimples.fim)) {
    ajuda.textContent = `A dispensa no app terminou em ${dispensaSimples.ultimoDia}: a opção não tem mais efeito, e a nota sai com o IBS/CBS.`;
  } else {
    ajuda.textContent = `Vale no app para as notas emitidas até ${dispensaSimples.ultimoDia}; depois, a nota volta a sair com o IBS/CBS. A decisão de usar a dispensa é da contabilidade.`;
  }
}

/** Com CRT 2 ou 4, o aviso junto do campo; salvar continua permitido (spec 0013, R13). */
function avisarCrt() {
  const aviso = avisosCrt[campo("crt").value];
  const el = $("#empresa-crt-aviso");
  el.hidden = !aviso;
  el.textContent = aviso ? `${aviso.charAt(0).toUpperCase()}${aviso.slice(1)}.` : "";
}
campo("crt").addEventListener("change", avisarCrt);
campo("crt").addEventListener("change", mostrarDispensa);

function lerFormulario() {
  const texto = (n) => campo(n).value.trim();
  const opcional = (n) => texto(n) || null;
  return {
    cnpj: texto("cnpj"),
    razaoSocial: texto("razaoSocial"),
    nomeFantasia: opcional("nomeFantasia"),
    logradouro: texto("logradouro"),
    numero: texto("numero"),
    complemento: opcional("complemento"),
    bairro: texto("bairro"),
    codigoMunicipio: texto("codigoMunicipio"),
    uf: campo("uf").value,
    cep: texto("cep"),
    telefone: opcional("telefone"),
    email: opcional("email"),
    ie: texto("ie"),
    crt: Number(campo("crt").value),
    aliquotaIbsSimples: opcional("aliquotaIbsSimples"),
    aliquotaCbsSimples: opcional("aliquotaCbsSimples"),
    creditoIcmsSimples: opcional("creditoIcmsSimples"),
    dispensaIbsCbsSimples: campo("dispensaIbsCbsSimples").checked,
  };
}

async function salvarEmpresa() {
  $("#aviso-empresa").hidden = true;
  try {
    await chamar("salvar_empresa", { id: editando?.id ?? null, formulario: lerFormulario() });
  } catch (e) {
    if (String(e).includes("já está cadastrada")) oferecerCadastroExistente();
    throw e;
  }
  toast(editando ? "Emitente atualizado." : "Emitente cadastrado.");
  return carregarEmpresas;
}

/** CNPJ repetido: oferece abrir o cadastro que já existe (ativo ou desativado). */
async function oferecerCadastroExistente() {
  const cnpj = campo("cnpj").value.replace(/[.\-/\s]/g, "").toUpperCase();
  const todas = await invoke("listar_empresas", { incluirDesativadas: true }).catch(() => []);
  const existente = todas.find((e) => e.cnpj === cnpj);
  if (!existente) return;
  const aviso = $("#aviso-empresa");
  aviso.innerHTML = existente.ativa
    ? `<span>Este CNPJ já está cadastrado.</span> <button type="button" class="botao pequeno" id="editar-existente">Editar o cadastro existente</button>`
    : `<span>Este CNPJ está cadastrado, mas desativado.</span> <button type="button" class="botao pequeno" id="reativar-existente">Reativar</button>`;
  aviso.hidden = false;
  $("#editar-existente")?.addEventListener("click", () => abrirFormulario(existente));
  $("#reativar-existente")?.addEventListener("click", async () => {
    try {
      await chamar("reativar_empresa", { id: existente.id });
      $("#dlg-empresa").close();
      toast("Emitente reativado.");
      await carregarEmpresas();
    } catch (e) {
      mostrarErro($("#erro-empresa"), e);
    }
  });
}

// Município pela tabela do IBGE (spec 0011, R3, R5, R6).
const descreverMunicipio = ligarCampoMunicipio(campo("codigoMunicipio"), $("#empresa-municipio-nome"), {
  uf: () => campo("uf").value,
  aoMudar: () => ($("#empresa-municipio-troca").hidden = true),
});

/**
 * Mostra "Nome/UF" do código no campo e, se o nome gravado (`gravado`) é diferente do oficial, a
 * dica de que ele será trocado ao salvar (R5).
 */
async function mostrarMunicipio(gravado) {
  const m = await descreverMunicipio();
  const troca = $("#empresa-municipio-troca");
  if (m && gravado && gravado !== m.nome) {
    troca.textContent = `O nome gravado, "${gravado}", será trocado pelo oficial, "${m.nome}", ao salvar.`;
    troca.hidden = false;
  }
}

/** A consulta trouxe o código do município: põe no campo e descreve (R6). */
function preencherMunicipio(codigo) {
  if (!codigo) return;
  preencher("codigoMunicipio", codigo);
  $("#empresa-municipio-troca").hidden = true;
  descreverMunicipio();
}

// Consultas de CNPJ e de CEP (spec 0010, R9 a R12).
const preencher = (nome, valor) => copiarSeVeio(campo(nome), valor);

const reiniciarConsultaCnpj = ligarConsultaCnpj({
  dlg: $("#dlg-empresa"),
  campo: campo("cnpj"),
  botao: $("#consultar-cnpj"),
  nome: campo("razaoSocial"),
  faixa: $("#situacao-empresa"),
  erro: $("#erro-empresa"),
  preencher: (d) => {
    preencher("razaoSocial", d.razao_social);
    preencher("nomeFantasia", d.nome_fantasia);
    preencher("logradouro", d.logradouro);
    preencher("numero", d.numero);
    preencher("complemento", d.complemento);
    preencher("bairro", d.bairro);
    preencher("cep", d.cep);
    preencherMunicipio(d.municipio);
    preencher("telefone", d.telefone);
    preencher("email", d.email);
    // R11: o CRT sugerido só vale para o emitente novo; na edição, o CRT não muda.
    if (!editando && d.crt_sugerido) {
      campo("crt").value = String(d.crt_sugerido);
      avisarCrt();
    }
  },
});

ligarConsultaCep({
  dlg: $("#dlg-empresa"),
  campo: campo("cep"),
  botao: $("#consultar-cep"),
  erro: $("#erro-empresa"),
  numero: campo("numero"),
  logradouro: campo("logradouro"),
  preencher: (d) => {
    preencher("logradouro", d.logradouro);
    preencher("bairro", d.bairro);
    preencherMunicipio(d.municipio);
  },
});

// "Não sei o CEP" (spec 0011, R7).
ligarBuscaCep($("#empresa-nao-sei-cep"), { cep: campo("cep"), municipio: campo("codigoMunicipio"), uf: campo("uf") });
