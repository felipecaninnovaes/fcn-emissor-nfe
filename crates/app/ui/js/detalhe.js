// Detalhe do emitente: certificado ativo, histórico, importação (R7, R8), Status da SEFAZ (R10),
// série e numeração da NF-e (spec 0003, R2), com "Conferir numeração" do emitente importado
// (spec 0021, R7), e o ambiente, com "Ativar Produção" e "Voltar para
// Homologação" (spec 0008, R1, R3, R5).

import { $, chamar, data, esc, invoke, mostrarErro, nomeAmbiente, toast } from "./util.js";
import { abrirFormulario, aliquotaEmTexto, carregarEmpresas, celulaCertificado } from "./empresas.js";
import { ErroCampo, abrirDialogo, limparErro } from "./formularios.js";
import { abrirConferencia } from "./transferencia.js";

/** Detalhe aberto (resposta de `detalhe_empresa`). */
let atual = null;
/** Arquivo escolhido no diálogo do sistema: só o índice e o nome; o caminho fica no Rust. */
let arquivo = null;

document.addEventListener("abrir-empresa", (ev) => abrirDetalhe(ev.detail).catch((e) => toast(String(e), true)));

async function abrirDetalhe(id) {
  atual = await invoke("detalhe_empresa", { id });
  renderizar();
  $("#status-resultado").innerHTML = "";
  $("#erro-ambiente").hidden = true;
  await carregarNumeracao();
  if (!$("#dlg-detalhe").open) $("#dlg-detalhe").showModal();
}

function renderizar() {
  const e = atual;
  $("#titulo-detalhe").textContent = e.razao_social;
  $("#detalhe-cnpj").textContent = `CNPJ ${e.cnpj} · IE ${e.ie} · CRT ${e.crt} · ${e.endereco.municipio}/${e.endereco.uf}`;
  // Spec 0012, R2: as alíquotas efetivas do Simples e a data da última mudança.
  const aliquota = (v) => (v === null || v === undefined ? "não informada" : `${aliquotaEmTexto(v)}%`);
  $("#detalhe-simples").textContent = `IBS no Simples: ${aliquota(e.p_ibs_sn_e4)} · CBS no Simples: ${aliquota(e.p_cbs_sn_e4)}${
    e.aliquotas_sn_alteradas_em ? ` · alteradas em ${data(e.aliquotas_sn_alteradas_em)}` : ""
  } · Crédito do ICMS: ${aliquota(e.p_cred_sn_e4)}${
    e.p_cred_sn_alterado_em ? ` (alterado em ${data(e.p_cred_sn_alterado_em)})` : ""
  }${e.crt === 1 ? ` · Sem IBS/CBS na dispensa do Simples: ${e.dispensa_ibs_cbs_sn ? "sim" : "não"}` : ""}`;
  const c = e.certificado;
  $("#detalhe-certificado").innerHTML = c
    ? `Ativo: <strong>${esc(c.titular)}</strong>, válido até ${celulaCertificado(c)}`
    : "Nenhum certificado ativo. Importe o certificado A1 (.pfx) da empresa.";
  $("#detalhe-aviso").innerHTML =
    c && c.aviso_vencimento
      ? `<div class="aviso atencao"><span>${
          c.vencido
            ? "O certificado ativo venceu. Importe o certificado novo."
            : `O certificado ativo vence em ${c.dias_para_vencer} dia(s). Providencie a renovação.`
        }</span></div>`
      : "";
  $("#detalhe-historico").innerHTML = e.certificados.length
    ? e.certificados
        .map(
          (h) => `<tr>
            <td>${esc(h.titular)}</td>
            <td>${esc(h.emissor)}</td>
            <td class="dado">${esc(data(h.valido_de))} a ${esc(data(h.valido_ate))}</td>
            <td>${
              h.ativo
                ? `<span class="selo autorizada">Ativo</span>`
                : `<button type="button" class="botao pequeno" data-ativar="${h.id}">Ativar</button>`
            }</td>
          </tr>`,
        )
        .join("")
    : `<tr><td colspan="4" class="vazio">Nenhum certificado importado.</td></tr>`;
  // Sem certificado ativo válido, o status fica indisponível e diz por quê (R10).
  $("#consultar-status").disabled = !podeConsultar();
  $("#status-ajuda").textContent = !c
    ? "Indisponível: importe e ative um certificado A1 para consultar a SEFAZ."
    : c.vencido
      ? "Indisponível: o certificado ativo está vencido. Importe o certificado novo."
      : `Consulta o serviço da SEFAZ-SP (${nomeAmbiente(e.ambiente)}) com o certificado ativo.`;
  renderizarAmbiente();
}

function renderizarAmbiente() {
  const ambiente = atual.ambiente;
  const producao = ambiente === "producao";
  $("#detalhe-ambiente").innerHTML = producao
    ? `<span class="selo producao">Produção</span> As notas deste emitente vão para a Produção da SEFAZ-SP e têm valor fiscal.`
    : `<span class="selo homologacao">Homologação</span> As notas deste emitente são de teste, sem valor fiscal.`;
  $("#ativar-producao").hidden = producao;
  $("#voltar-homologacao").hidden = !producao;
  $("#numeracao-legenda").textContent = `Série e numeração da NF-e (${nomeAmbiente(ambiente)})`;
  // Spec 0021, R7: o emitente importado só emite depois de conferir a numeração.
  $("#numeracao-conferir").hidden = !atual.conferir_numeracao;
  $("#status-legenda").textContent = `Status da SEFAZ (${nomeAmbiente(ambiente)} SP)`;
}

function podeConsultar() {
  return !!atual?.certificado && !atual.certificado.vencido;
}

$("#detalhe-historico").addEventListener("click", async (ev) => {
  const b = ev.target.closest("button[data-ativar]");
  if (!b) return;
  try {
    await chamar("ativar_certificado", { empresaId: atual.id, certificadoId: Number(b.dataset.ativar) });
    toast("Certificado ativado.");
    await abrirDetalhe(atual.id);
    await carregarEmpresas();
  } catch (e) {
    toast(String(e), true);
  }
});

$("#detalhe-editar").addEventListener("click", () => {
  $("#dlg-detalhe").close();
  abrirFormulario(atual);
});

$("#detalhe-desativar").addEventListener("click", async () => {
  if (!confirm(`Desativar ${atual.razao_social}? O cadastro continua guardado e pode ser reativado.`)) return;
  try {
    await chamar("desativar_empresa", { id: atual.id });
    $("#dlg-detalhe").close();
    toast("Emitente desativado.");
    await carregarEmpresas();
  } catch (e) {
    toast(String(e), true);
  }
});

// ---------------------------------------------------------------- importar certificado

$("#detalhe-importar").addEventListener("click", () => {
  arquivo = null;
  $("#form-certificado").reset();
  $("#cert-empresa").textContent = `${atual.razao_social} — CNPJ ${atual.cnpj}`;
  abrirDialogo($("#dlg-certificado"), {
    erro: $("#erro-certificado"),
    // Spec 0010, R15: a senha vazia ou errada volta com o campo "senha".
    mapa: { senha: "senha" },
    salvar: importarCertificado,
  });
});

$("#escolher-certificado").addEventListener("click", async () => {
  try {
    const escolhido = await invoke("escolher_certificado");
    if (!escolhido) return;
    arquivo = escolhido;
    $("#certificado-arquivo").value = escolhido.nome;
    limparErro($("#certificado-arquivo"));
    $("#certificado-senha").focus();
  } catch (e) {
    mostrarErro($("#erro-certificado"), e);
  }
});

async function importarCertificado() {
  if (!arquivo) throw new ErroCampo("arquivo", "Escolha o arquivo do certificado.");
  const senha = $("#certificado-senha").value;
  const c = await chamar("importar_certificado", { empresaId: atual.id, arquivo: arquivo.id, senha });
  $("#certificado-senha").value = "";
  toast(`Certificado de ${c.titular} importado (válido até ${data(c.valido_ate)}).`);
  return async () => {
    await abrirDetalhe(atual.id);
    await carregarEmpresas();
  };
}

// ---------------------------------------------------------------- status da SEFAZ (R10)

$("#consultar-status").addEventListener("click", async () => {
  const botao = $("#consultar-status");
  const saida = $("#status-resultado");
  // Uma consulta por vez: o botão fica travado até a resposta (o Rust também recusa a segunda).
  botao.disabled = true;
  botao.textContent = "Consultando…";
  saida.innerHTML = "";
  try {
    const r = await chamar("status_sefaz", { empresaId: atual.id });
    const classe = r.c_stat === 107 ? "ok" : "atencao";
    saida.innerHTML = `<div class="aviso ${classe}"><span><strong>cStat ${r.c_stat}</strong> — ${esc(r.x_motivo)}${
      r.t_med ? ` · tempo médio ${esc(r.t_med)} s` : ""
    }${r.orientacao ? `<br>${esc(r.orientacao)}` : ""}</span></div>`;
  } catch (e) {
    saida.innerHTML = `<div class="aviso erro" role="alert"><span>${esc(e)}</span></div>`;
  } finally {
    botao.textContent = "Status da SEFAZ";
    botao.disabled = !podeConsultar();
  }
});

// ---------------------------------------------------------------- numeração (spec 0003, R2)

/** Série e próximo número dos campos, só com dígitos; vazio não vira 0. Inválido: null. */
function lerNumeracao(campoSerie, campoProximo) {
  const serie = $(campoSerie).value.trim();
  const proximo = $(campoProximo).value.trim();
  if (!/^\d+$/.test(serie) || !/^\d+$/.test(proximo)) return null;
  return { serie: Number(serie), proximoNumero: Number(proximo) };
}

async function carregarNumeracao() {
  $("#erro-numeracao").hidden = true;
  const n = await invoke("numeracao", { empresaId: atual.id });
  $("#numeracao-serie").value = n.serie;
  $("#numeracao-proximo").value = n.proximoNumero;
}

$("#salvar-numeracao").addEventListener("click", async () => {
  const erro = $("#erro-numeracao");
  erro.hidden = true;
  const numeracao = lerNumeracao("#numeracao-serie", "#numeracao-proximo");
  if (!numeracao) return mostrarErro(erro, "Série e próximo número são números inteiros.");
  const { serie, proximoNumero } = numeracao;
  try {
    await chamar("alterar_numeracao", { empresaId: atual.id, serie, proximoNumero });
    toast("Numeração salva.");
    await carregarNumeracao();
  } catch (e) {
    mostrarErro(erro, e);
  }
});

$("#conferir-numeracao").addEventListener("click", async () => {
  try {
    await abrirConferencia(atual, async () => {
      await abrirDetalhe(atual.id);
      await carregarEmpresas();
    });
  } catch (e) {
    mostrarErro($("#erro-numeracao"), e);
  }
});

// ---------------------------------------------------------------- ambiente (spec 0008)

/** CNPJ esperado no diálogo, só letras e números, em maiúsculas. */
let cnpjEsperado = "";
let pendenciaAtivacao = null;

const normalizarCnpj = (texto) => texto.replace(/[^0-9a-z]/gi, "").toUpperCase();

function atualizarBotaoAtivar() {
  const confere = normalizarCnpj($("#producao-cnpj").value) === cnpjEsperado;
  $("#producao-ativar").disabled = !confere || !!pendenciaAtivacao;
  $("#producao-cnpj-ajuda").textContent = confere
    ? "CNPJ confere."
    : 'Com ou sem pontuação. "Ativar Produção" só fica disponível com o CNPJ igual ao cadastrado.';
}

$("#ativar-producao").addEventListener("click", async () => {
  $("#erro-ambiente").hidden = true;
  try {
    const p = await chamar("preparar_ativacao_producao", { empresaId: atual.id });
    cnpjEsperado = normalizarCnpj(p.cnpj);
    pendenciaAtivacao = p.pendencia;
    $("#producao-emitente").textContent = `${p.razaoSocial} — CNPJ ${p.cnpj}`;
    $("#producao-cnpj-esperado").textContent = p.cnpj;
    $("#producao-serie").value = p.numeracao.serie;
    $("#producao-proximo").value = p.numeracao.proximoNumero;
    $("#producao-cnpj").value = "";
    $("#producao-pendencia").hidden = !p.pendencia;
    $("#producao-pendencia").textContent = p.pendencia ? `Não é possível ativar agora: ${p.pendencia}.` : "";
    $("#erro-producao").hidden = true;
    $("#producao-ativar").textContent = "Ativar Produção";
    atualizarBotaoAtivar();
    $("#dlg-producao").showModal();
  } catch (e) {
    mostrarErro($("#erro-ambiente"), e);
  }
});

$("#producao-cnpj").addEventListener("input", atualizarBotaoAtivar);

$("#producao-ativar").addEventListener("click", async () => {
  const botao = $("#producao-ativar");
  const erro = $("#erro-producao");
  erro.hidden = true;
  const numeracao = lerNumeracao("#producao-serie", "#producao-proximo");
  if (!numeracao) return mostrarErro(erro, "Preencha a série e o próximo número de Produção com números inteiros.");
  const { serie, proximoNumero } = numeracao;
  // Uma ativação por vez: o botão fica travado até a resposta (o Rust também recusa a segunda).
  botao.disabled = true;
  botao.textContent = "Consultando a SEFAZ de Produção…";
  try {
    await chamar("ativar_producao", {
      empresaId: atual.id,
      cnpj: $("#producao-cnpj").value,
      serie,
      proximoNumero,
    });
    $("#producao-cnpj").value = "";
    $("#dlg-producao").close();
    toast("Produção ativada: as próximas notas deste emitente têm valor fiscal.");
    await abrirDetalhe(atual.id);
    await carregarEmpresas();
  } catch (e) {
    mostrarErro(erro, e);
    botao.textContent = "Ativar Produção";
    atualizarBotaoAtivar();
  }
});

$("#voltar-homologacao").addEventListener("click", async () => {
  $("#erro-ambiente").hidden = true;
  const pergunta = `Voltar ${atual.razao_social} para Homologação? As próximas notas serão de teste, sem valor fiscal. A numeração de Produção fica guardada.`;
  if (!confirm(pergunta)) return;
  try {
    await chamar("voltar_homologacao", { empresaId: atual.id });
    toast("Emitente de volta em Homologação.");
    await abrirDetalhe(atual.id);
    await carregarEmpresas();
  } catch (e) {
    mostrarErro($("#erro-ambiente"), e);
  }
});
