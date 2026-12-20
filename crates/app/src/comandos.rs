//! Comandos chamados pela interface. Só repassam para os serviços da biblioteca
//! (`emissor_nfe::servicos`), onde está a lógica testada sem janela.

use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use emissor_nfe::cep::DadosCep;
use emissor_nfe::cnpj::DadosCnpj;
use emissor_nfe::emissao::montagem::{self, Esperado, FormularioEmissao, Revisao};
use emissor_nfe::servicos::ambiente::{self, PreparoAtivacao};
use emissor_nfe::servicos::arquivamento::{self, ComAviso, PastaNotas, ResumoGravacao};
use emissor_nfe::servicos::cadastros::{self, ProdutoComNcm};
use emissor_nfe::servicos::cancelamento::{self, PreparoCancelamento};
use emissor_nfe::servicos::carta_correcao::{self, PreparoCartaCorrecao};
use emissor_nfe::servicos::certificados::{self, ArquivoEscolhido, CertificadoImportado};
use emissor_nfe::servicos::cofre::{self, SituacaoCofre};
use emissor_nfe::servicos::exportar::{self, Exportacao};
use emissor_nfe::servicos::importacao::{self, Leitura};
use emissor_nfe::servicos::notas::{self, DetalheNota, Disponibilidade};
use emissor_nfe::servicos::status::{self, ResultadoStatus};
use emissor_nfe::servicos::transferencia;
use emissor_nfe::servicos::{consultas, empresas};
use emissor_nfe::{Estado, R, raizes, texto, xsd};
use nfe_cert::CertificadoA1;
use nfe_db::busca::{Mes, Pagina};
use nfe_db::cancelamentos::Cancelamento;
use nfe_db::cartas_correcao::CartaCorrecao;
use nfe_db::certificados::EmpresaNaLista;
use nfe_db::destinatarios::{Destinatario, FormularioDestinatario};
use nfe_db::empresas::{Empresa, FormularioEmpresa};
use nfe_db::importacao::{Desfecho, LinhaImportacao, ModoExistente, Previa};
use nfe_db::notas::Nota;
use nfe_db::numeracao::Numeracao;
use nfe_db::pacote::EXTENSAO;
use nfe_db::produtos::FormularioProduto;
use nfe_db::responsavel::{FormularioResponsavel, ResumoResponsavel};
use nfe_db::transferencia::{Importada, ItemPrevia};
use nfe_sefaz::{Ambiente, ClienteSefaz};

/// Roda o trabalho numa thread bloqueante. As migrações do sqlx usam `&mut conexão`, e o rustc não
/// consegue provar `Send` para isso dentro de um comando do Tauri; ali o futuro nunca cruza
/// threads, então não precisa ser `Send`. Copiado do app do Emissor de NFS-e.
async fn em_thread_bloqueante<F, Fut, T>(trabalho: F) -> Result<T, tauri::Error>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T>,
    T: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || tauri::async_runtime::block_on(trabalho())).await
}

/// Acesso à SEFAZ-SP do ambiente pedido, com o certificado do emitente e as raízes do app.
fn cliente_sefaz(certificado: &CertificadoA1, ambiente: Ambiente) -> R<ClienteSefaz> {
    ClienteSefaz::novo(certificado, &raizes::todas(), ambiente).map_err(texto)
}

#[tauri::command]
pub fn versao_app() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Versão nova publicada nas Releases do GitHub (spec 0017, R7).
#[derive(serde::Serialize)]
pub struct Atualizacao {
    versao: String,
    notas: Option<String>,
}

/// Andamento do download, no evento `progresso-atualizacao`.
#[derive(Clone, serde::Serialize)]
pub struct ProgressoAtualizacao {
    baixado: usize,
    total: Option<u64>,
}

/// Consulta o `latest.json` da última Release; `None` quando já está na versão mais nova. Ao abrir
/// (`ao_abrir`), o build de desenvolvimento não procura (spec 0017, R10).
#[tauri::command]
pub async fn procurar_atualizacao(app: AppHandle, ao_abrir: bool) -> R<Option<Atualizacao>> {
    use tauri_plugin_updater::UpdaterExt;
    if ao_abrir && emissor_nfe::pasta_dados::DESENVOLVIMENTO {
        return Ok(None);
    }
    let nova = app.updater().map_err(texto)?.check().await.map_err(texto)?;
    Ok(nova.map(|u| Atualizacao {
        versao: u.version,
        notas: u.body,
    }))
}

/// Baixa, confere a assinatura com a chave pública embutida, instala e abre o app de novo (spec
/// 0017, R8). Só com a atualização reservada: sem operação na SEFAZ em andamento e nenhuma
/// começando até o fim (R9). No Windows, o plugin fecha o app e o instalador o abre de novo; no
/// macOS e no Linux, ele só troca o pacote e volta, e o reinício é aqui, ainda com a reserva.
#[tauri::command]
pub async fn instalar_atualizacao(app: AppHandle, estado: State<'_, Estado>) -> R<()> {
    use tauri::Emitter;
    use tauri_plugin_updater::UpdaterExt;
    let _reserva = estado.reservar_atualizacao()?;
    let Some(nova) = app.updater().map_err(texto)?.check().await.map_err(texto)? else {
        return Err("o app já está na versão mais nova".into());
    };
    tracing::info!(versao = %nova.version, "instalando a atualização do app");
    let mut baixado = 0;
    nova.download_and_install(
        |pedaco, total| {
            baixado += pedaco;
            // Sem a janela, só o andamento deixa de aparecer; a instalação continua.
            let _ = app.emit("progresso-atualizacao", ProgressoAtualizacao { baixado, total });
        },
        || {},
    )
    .await
    .map_err(|e| format!("não foi possível atualizar: {e}"))?;
    app.restart()
}

#[tauri::command]
pub async fn situacao_cofre(estado: State<'_, Estado>) -> R<SituacaoCofre> {
    cofre::situacao(&estado).await
}

#[tauri::command]
pub async fn criar_cofre(app: AppHandle, senha: String) -> R<()> {
    em_thread_bloqueante(move || async move { cofre::criar(&app.state::<Estado>(), senha).await })
        .await
        .map_err(texto)?
}

#[tauri::command]
pub async fn abrir_cofre(app: AppHandle, senha: String) -> R<()> {
    em_thread_bloqueante(move || async move { cofre::abrir(&app.state::<Estado>(), senha).await })
        .await
        .map_err(texto)?
}

#[tauri::command]
pub async fn bloquear_cofre(estado: State<'_, Estado>) -> R<()> {
    cofre::bloquear(&estado).await
}

#[tauri::command]
pub async fn listar_empresas(estado: State<'_, Estado>, incluir_desativadas: bool) -> R<Vec<EmpresaNaLista>> {
    empresas::listar(&estado, incluir_desativadas).await
}

#[tauri::command]
pub async fn detalhe_empresa(estado: State<'_, Estado>, id: i64) -> R<empresas::DetalheEmpresa> {
    empresas::detalhe(&estado, id).await
}

#[tauri::command]
pub async fn salvar_empresa(estado: State<'_, Estado>, id: Option<i64>, formulario: FormularioEmpresa) -> R<Empresa> {
    empresas::salvar(&estado, id, formulario).await
}

#[tauri::command]
pub async fn desativar_empresa(estado: State<'_, Estado>, id: i64) -> R<()> {
    empresas::desativar(&estado, id).await
}

#[tauri::command]
pub async fn reativar_empresa(estado: State<'_, Estado>, id: i64) -> R<()> {
    empresas::reativar(&estado, id).await
}

#[tauri::command]
pub async fn consultar_cnpj(estado: State<'_, Estado>, cnpj: String) -> R<DadosCnpj> {
    consultas::consultar_cnpj(&estado, &cnpj).await
}

#[tauri::command]
pub async fn consultar_cep(estado: State<'_, Estado>, cep: String) -> R<DadosCep> {
    consultas::consultar_cep(&estado, &cep).await
}

/// Tabela de municípios embutida: não lê dados do usuário, dispensa o cofre (spec 0011, R2).
#[tauri::command]
pub fn buscar_municipios(termo: String, uf: String) -> R<consultas::Municipios> {
    consultas::buscar_municipios(&termo, &uf)
}

/// Tabela NCM embutida: não lê dados do usuário, dispensa o cofre (spec 0019, R4).
#[tauri::command]
pub fn buscar_ncm(termo: String) -> consultas::NcmBusca {
    consultas::buscar_ncm(&termo)
}

#[tauri::command]
pub async fn buscar_cep_por_endereco(
    estado: State<'_, Estado>,
    uf: String,
    municipio: String,
    logradouro: String,
) -> R<Vec<DadosCep>> {
    consultas::buscar_cep_por_endereco(&estado, &uf, &municipio, &logradouro).await
}

/// Abre o seletor de arquivos do sistema para o `.pfx`. O caminho fica no lado Rust; a interface
/// recebe só o índice e o nome. `None` se cancelar.
#[tauri::command]
pub async fn escolher_certificado(app: AppHandle, estado: State<'_, Estado>) -> R<Option<ArquivoEscolhido>> {
    let (envio, recebimento) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Escolher certificado A1")
        .add_filter("Certificado A1", &["pfx", "p12"])
        .pick_file(move |a| {
            let _ = envio.send(a);
        });
    let Some(arquivo) = recebimento.await.map_err(texto)? else {
        return Ok(None);
    };
    let caminho = arquivo.into_path().map_err(texto)?;
    Ok(Some(certificados::registrar_arquivo(&estado, caminho)))
}

#[tauri::command]
pub async fn importar_certificado(
    estado: State<'_, Estado>,
    empresa_id: i64,
    arquivo: usize,
    senha: String,
) -> R<CertificadoImportado> {
    certificados::importar(&estado, empresa_id, arquivo, senha).await
}

#[tauri::command]
pub async fn ativar_certificado(estado: State<'_, Estado>, empresa_id: i64, certificado_id: i64) -> R<()> {
    certificados::ativar(&estado, empresa_id, certificado_id).await
}

#[tauri::command]
pub async fn responsavel_tecnico(estado: State<'_, Estado>) -> R<Option<ResumoResponsavel>> {
    cadastros::responsavel_tecnico(&estado).await
}

#[tauri::command]
pub async fn salvar_responsavel_tecnico(
    estado: State<'_, Estado>,
    formulario: FormularioResponsavel,
) -> R<ResumoResponsavel> {
    cadastros::salvar_responsavel_tecnico(&estado, formulario).await
}

#[tauri::command]
pub async fn numeracao(estado: State<'_, Estado>, empresa_id: i64) -> R<Numeracao> {
    cadastros::numeracao(&estado, empresa_id).await
}

#[tauri::command]
pub async fn alterar_numeracao(
    estado: State<'_, Estado>,
    empresa_id: i64,
    serie: u16,
    proximo_numero: u32,
) -> R<Numeracao> {
    cadastros::alterar_numeracao(&estado, empresa_id, Numeracao { serie, proximo_numero }).await
}

#[tauri::command]
pub async fn listar_destinatarios(
    estado: State<'_, Estado>,
    empresa_id: i64,
    termo: String,
    incluir_desativados: bool,
    pagina: usize,
    por_pagina: usize,
) -> R<Pagina<Destinatario>> {
    cadastros::listar_destinatarios(&estado, empresa_id, &termo, incluir_desativados, pagina, por_pagina).await
}

#[tauri::command]
pub async fn buscar_destinatarios(estado: State<'_, Estado>, empresa_id: i64, termo: String) -> R<Vec<Destinatario>> {
    cadastros::buscar_destinatarios(&estado, empresa_id, &termo).await
}

#[tauri::command]
pub async fn destinatario_por_id(estado: State<'_, Estado>, empresa_id: i64, id: i64) -> R<Option<Destinatario>> {
    cadastros::destinatario_por_id(&estado, empresa_id, id).await
}

#[tauri::command]
pub async fn salvar_destinatario(
    estado: State<'_, Estado>,
    empresa_id: i64,
    id: Option<i64>,
    formulario: FormularioDestinatario,
) -> R<Destinatario> {
    cadastros::salvar_destinatario(&estado, empresa_id, id, formulario).await
}

#[tauri::command]
pub async fn desativar_destinatario(estado: State<'_, Estado>, id: i64) -> R<()> {
    cadastros::desativar_destinatario(&estado, id).await
}

#[tauri::command]
pub async fn reativar_destinatario(estado: State<'_, Estado>, id: i64) -> R<()> {
    cadastros::reativar_destinatario(&estado, id).await
}

#[tauri::command]
pub async fn listar_produtos(
    estado: State<'_, Estado>,
    empresa_id: i64,
    termo: String,
    incluir_desativados: bool,
    pagina: usize,
    por_pagina: usize,
) -> R<Pagina<ProdutoComNcm>> {
    cadastros::listar_produtos(&estado, empresa_id, &termo, incluir_desativados, pagina, por_pagina).await
}

#[tauri::command]
pub async fn buscar_produtos(estado: State<'_, Estado>, empresa_id: i64, termo: String) -> R<Vec<ProdutoComNcm>> {
    cadastros::buscar_produtos(&estado, empresa_id, &termo).await
}

#[tauri::command]
pub async fn produtos_por_id(estado: State<'_, Estado>, empresa_id: i64, ids: Vec<i64>) -> R<Vec<ProdutoComNcm>> {
    cadastros::produtos_por_id(&estado, empresa_id, &ids).await
}

#[tauri::command]
pub async fn salvar_produto(
    estado: State<'_, Estado>,
    empresa_id: i64,
    id: Option<i64>,
    formulario: FormularioProduto,
) -> R<ProdutoComNcm> {
    cadastros::salvar_produto(&estado, empresa_id, id, formulario).await
}

/// "Importar produtos (CSV)" (spec 0020, R1): abre o seletor do sistema, lê o arquivo escolhido e
/// devolve as linhas e a prévia. O caminho fica no lado Rust. `None` se cancelar.
#[tauri::command]
pub async fn escolher_csv_produtos(app: AppHandle, estado: State<'_, Estado>, empresa_id: i64) -> R<Option<Leitura>> {
    importacao::permitida(&estado, empresa_id).await?;
    let (envio, recebimento) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Importar produtos")
        .add_filter("CSV de produtos", &["csv"])
        .pick_file(move |a| {
            let _ = envio.send(a);
        });
    let Some(arquivo) = recebimento.await.map_err(texto)? else {
        return Ok(None);
    };
    let caminho = arquivo.into_path().map_err(texto)?;
    importacao::ler_arquivo(&estado, empresa_id, &caminho).await.map(Some)
}

#[tauri::command]
pub async fn conferir_importacao(
    estado: State<'_, Estado>,
    empresa_id: i64,
    linhas: Vec<LinhaImportacao>,
    modo: ModoExistente,
) -> R<Previa> {
    importacao::conferir(&estado, empresa_id, &linhas, modo).await
}

#[tauri::command]
pub async fn importar_produtos(
    estado: State<'_, Estado>,
    empresa_id: i64,
    linhas: Vec<LinhaImportacao>,
    modo: ModoExistente,
) -> R<Desfecho> {
    importacao::importar(&estado, empresa_id, &linhas, modo).await
}

#[tauri::command]
pub async fn desativar_produto(estado: State<'_, Estado>, id: i64) -> R<()> {
    cadastros::desativar_produto(&estado, id).await
}

#[tauri::command]
pub async fn reativar_produto(estado: State<'_, Estado>, id: i64) -> R<()> {
    cadastros::reativar_produto(&estado, id).await
}

/// Dados do diálogo "Ativar Produção" (spec 0008, R3): a numeração de Produção guardada e o envio
/// sem resposta que impede a troca, se houver.
#[tauri::command]
pub async fn preparar_ativacao_producao(estado: State<'_, Estado>, empresa_id: i64) -> R<PreparoAtivacao> {
    ambiente::preparar_ativacao(&estado, empresa_id).await
}

/// Ativa a Produção do emitente (spec 0008, R3, R4): confere o CNPJ digitado, a numeração e as
/// pré-condições e consulta o status da SEFAZ-SP de Produção com o certificado ativo. O CNPJ
/// digitado não vai para o log nem para a auditoria.
#[tauri::command]
pub async fn ativar_producao(
    estado: State<'_, Estado>,
    empresa_id: i64,
    cnpj: String,
    serie: u16,
    proximo_numero: u32,
) -> R<Empresa> {
    ambiente::ativar_producao(
        &estado,
        empresa_id,
        &cnpj,
        Numeracao { serie, proximo_numero },
        cliente_sefaz,
    )
    .await
}

/// Volta o emitente para Homologação (spec 0008, R5).
#[tauri::command]
pub async fn voltar_homologacao(estado: State<'_, Estado>, empresa_id: i64) -> R<Empresa> {
    ambiente::voltar_homologacao(&estado, empresa_id).await
}

/// "Status da SEFAZ" do emitente, com o certificado ativo, no ambiente do emitente. O servidor é validado
/// pelo repositório do sistema e pelas raízes ICP-Brasil embutidas (ADR 0008).
#[tauri::command]
pub async fn status_sefaz(estado: State<'_, Estado>, empresa_id: i64) -> R<ResultadoStatus> {
    status::consultar(&estado, empresa_id, cliente_sefaz).await
}

/// Formas de pagamento oferecidas na emissão, a natureza sugerida, os códigos de atividade do
/// Simples do produto (spec 0012, R3) e o fim da dispensa do Simples (spec 0015).
#[tauri::command]
pub fn opcoes_emissao() -> serde_json::Value {
    let fim_dispensa = emissor_nfe::emissao::regras::fim_da_dispensa_do_simples();
    serde_json::json!({
        "formasPagamento": montagem::FORMAS_DE_PAGAMENTO
            .iter()
            .map(|(codigo, texto)| serde_json::json!({ "codigo": codigo, "texto": texto }))
            .collect::<Vec<_>>(),
        "naturezaPadrao": montagem::NATUREZA_PADRAO,
        "atividadesSimples": nfe_core::AtividadeSimples::TODAS
            .iter()
            .map(|a| serde_json::json!({ "codigo": a.codigo(), "texto": a.descricao() }))
            .collect::<Vec<_>>(),
        "tributacao": opcoes_tributacao(),
        // Spec 0015, R1 e R2: o fim da dispensa do Simples no app, para a dica da opção.
        "dispensaSimples": {
            "fim": fim_dispensa.to_rfc3339(),
            "ultimoDia": (fim_dispensa - chrono::TimeDelta::seconds(1)).format("%d/%m/%Y").to_string(),
        },
        // Spec 0013, R13: com CRT 2 ou 4, o cadastro do emitente mostra o aviso junto do campo.
        "crts": (1..=4u8)
            .filter_map(|c| nfe_core::Crt::parse(c).ok())
            .map(|c| serde_json::json!({
                "codigo": c.codigo(),
                "texto": c.descricao(),
                "aviso": (!c.emite()).then_some(nfe_core::AVISO_CRT_SEM_EMISSAO),
            }))
            .collect::<Vec<_>>(),
    })
}

/// Listas da tributação do produto (spec 0013, R1, R3, R4, R6 e R7): códigos com a descrição e,
/// no CST do ICMS, os campos que cada um pede, para o formulário mostrar só esses.
fn opcoes_tributacao() -> serde_json::Value {
    use nfe_core::{Csosn, CstIbsCbs, CstIcms, Origem};
    let lista = |itens: Vec<(&str, &str)>| {
        itens
            .into_iter()
            .map(|(codigo, texto)| serde_json::json!({ "codigo": codigo, "texto": texto }))
            .collect::<Vec<_>>()
    };
    serde_json::json!({
        "origens": lista(Origem::TODAS.iter().map(|o| (o.codigo(), o.descricao())).collect()),
        "csosns": lista(Csosn::TODAS.iter().map(|c| (c.codigo(), c.descricao())).collect()),
        "cstsIcms": CstIcms::TODAS
            .iter()
            .map(|c| serde_json::json!({
                "codigo": c.codigo(),
                "texto": c.descricao(),
                "aliquota": c.aliquota(),
                "reducao": c.reducao(),
                "diferimento": c.diferimento(),
                "exigeCbenef": c.exige_cbenef(),
            }))
            .collect::<Vec<_>>(),
        "cstsIbsCbs": CstIbsCbs::TODAS
            .iter()
            .map(|c| serde_json::json!({
                "codigo": c.codigo(),
                "texto": c.descricao(),
                "exigeReducao": c.exige_reducao(),
            }))
            .collect::<Vec<_>>(),
    })
}

#[tauri::command]
pub async fn disponibilidade_emissao(estado: State<'_, Estado>, empresa_id: i64) -> R<Disponibilidade> {
    notas::disponibilidade(&estado, empresa_id).await
}

#[tauri::command]
pub async fn preparar_emissao(estado: State<'_, Estado>, empresa_id: i64, formulario: FormularioEmissao) -> R<Revisao> {
    notas::preparar(&estado, empresa_id, formulario).await
}

/// Confirma a emissão revisada: reserva o número, envia à SEFAZ-SP do ambiente do emitente e grava
/// o desfecho. Ambiente, série e número são os da revisão; se mudaram, nada é gravado.
#[tauri::command]
pub async fn confirmar_emissao(
    app: AppHandle,
    empresa_id: i64,
    formulario: FormularioEmissao,
    ambiente_esperado: Ambiente,
    serie_esperada: u16,
    numero_esperado: u32,
) -> R<ComAviso<Nota>> {
    let esperado = Esperado {
        ambiente: ambiente_esperado,
        serie: serie_esperada,
        numero: numero_esperado,
    };
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        notas::confirmar(
            &app.state::<Estado>(),
            empresa_id,
            formulario,
            esperado,
            &validador,
            cliente_sefaz,
        )
        .await
    })
    .await
    .map_err(texto)?
}

/// Sem `ambiente`, lista as notas do ambiente atual do emitente. `termo` e `mes` ("AAAA-MM")
/// filtram a lista (spec 0016, R7 a R9).
#[tauri::command]
pub async fn listar_notas(
    estado: State<'_, Estado>,
    empresa_id: i64,
    ambiente: Option<Ambiente>,
    termo: Option<String>,
    mes: Option<String>,
) -> R<Vec<Nota>> {
    notas::buscar(
        &estado,
        empresa_id,
        ambiente,
        termo.as_deref().unwrap_or(""),
        mes.as_deref(),
    )
    .await
}

/// Meses com nota do emitente no ambiente, para o filtro "Mês" da tela Notas (spec 0016, R8).
#[tauri::command]
pub async fn meses_notas(estado: State<'_, Estado>, empresa_id: i64, ambiente: Option<Ambiente>) -> R<Vec<Mes>> {
    notas::meses(&estado, empresa_id, ambiente).await
}

#[tauri::command]
pub async fn detalhe_nota(estado: State<'_, Estado>, nota_id: i64) -> R<DetalheNota> {
    notas::detalhe(&estado, nota_id).await
}

/// Reenvia a nota rejeitada com o formulário corrigido, com a mesma série e o mesmo número.
#[tauri::command]
pub async fn reenviar_nota(
    app: AppHandle,
    empresa_id: i64,
    nota_id: i64,
    formulario: FormularioEmissao,
) -> R<ComAviso<Nota>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        notas::reenviar(
            &app.state::<Estado>(),
            empresa_id,
            nota_id,
            formulario,
            &validador,
            cliente_sefaz,
        )
        .await
    })
    .await
    .map_err(texto)?
}

/// "Consultar na SEFAZ" da nota incerta.
#[tauri::command]
pub async fn consultar_nota(app: AppHandle, empresa_id: i64, nota_id: i64) -> R<ComAviso<Nota>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        notas::consultar(&app.state::<Estado>(), empresa_id, nota_id, &validador, cliente_sefaz).await
    })
    .await
    .map_err(texto)?
}

/// Dados do diálogo "Cancelar nota", com o aviso de prazo. Não grava nada.
#[tauri::command]
pub async fn preparar_cancelamento(estado: State<'_, Estado>, empresa_id: i64, nota_id: i64) -> R<PreparoCancelamento> {
    cancelamento::preparar(&estado, empresa_id, nota_id).await
}

/// Pede o cancelamento da nota autorizada (evento 110111) com a justificativa.
#[tauri::command]
pub async fn cancelar_nota(
    app: AppHandle,
    empresa_id: i64,
    nota_id: i64,
    justificativa: String,
) -> R<ComAviso<Cancelamento>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        cancelamento::cancelar(
            &app.state::<Estado>(),
            empresa_id,
            nota_id,
            &justificativa,
            &validador,
            cliente_sefaz,
        )
        .await
    })
    .await
    .map_err(texto)?
}

/// "Consultar na SEFAZ" do cancelamento incerto.
#[tauri::command]
pub async fn consultar_cancelamento(app: AppHandle, empresa_id: i64, nota_id: i64) -> R<ComAviso<Cancelamento>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        cancelamento::consultar(&app.state::<Estado>(), empresa_id, nota_id, &validador, cliente_sefaz).await
    })
    .await
    .map_err(texto)?
}

/// Dados do diálogo "Carta de correção": sequência, correção anterior e condições de uso. Não grava
/// nada.
#[tauri::command]
pub async fn preparar_carta_correcao(
    estado: State<'_, Estado>,
    empresa_id: i64,
    nota_id: i64,
) -> R<PreparoCartaCorrecao> {
    carta_correcao::preparar(&estado, empresa_id, nota_id).await
}

/// Envia uma carta de correção (evento 110110) da nota autorizada com o texto da correção.
#[tauri::command]
pub async fn enviar_carta_correcao(
    app: AppHandle,
    empresa_id: i64,
    nota_id: i64,
    correcao: String,
) -> R<ComAviso<CartaCorrecao>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        carta_correcao::enviar(
            &app.state::<Estado>(),
            empresa_id,
            nota_id,
            &correcao,
            &validador,
            cliente_sefaz,
        )
        .await
    })
    .await
    .map_err(texto)?
}

/// "Consultar na SEFAZ" da carta de correção incerta.
#[tauri::command]
pub async fn consultar_carta_correcao(app: AppHandle, empresa_id: i64, nota_id: i64) -> R<ComAviso<CartaCorrecao>> {
    em_thread_bloqueante(move || async move {
        let validador = xsd::validador(&app.state::<Estado>().dados)?;
        carta_correcao::consultar(&app.state::<Estado>(), empresa_id, nota_id, &validador, cliente_sefaz).await
    })
    .await
    .map_err(texto)?
}

/// Exporta a nota: o usuário escolhe a pasta no seletor do sistema e o caminho fica no lado Rust.
/// `None` se cancelar.
#[tauri::command]
pub async fn exportar_nota(
    app: AppHandle,
    estado: State<'_, Estado>,
    empresa_id: i64,
    nota_id: i64,
) -> R<Option<Exportacao>> {
    let (envio, recebimento) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Escolher a pasta para exportar a NF-e")
        .pick_folder(move |pasta| {
            let _ = envio.send(pasta);
        });
    let Some(pasta) = recebimento.await.map_err(texto)? else {
        return Ok(None);
    };
    let pasta = pasta.into_path().map_err(texto)?;
    exportar::exportar(&estado, empresa_id, nota_id, &pasta).await.map(Some)
}

/// "Gravar as que faltam na pasta" do emitente, nos dois ambientes (spec 0009, R8).
#[tauri::command]
pub async fn gravar_notas_que_faltam(app: AppHandle, empresa_id: i64) -> R<ResumoGravacao> {
    em_thread_bloqueante(
        move || async move { arquivamento::gravar_as_que_faltam(&app.state::<Estado>(), empresa_id).await },
    )
    .await
    .map_err(texto)?
}

/// A pasta raiz das notas, para a tela Configurações (spec 0009, R9).
#[tauri::command]
pub async fn obter_pasta_notas(estado: State<'_, Estado>) -> R<PastaNotas> {
    arquivamento::obter(&estado).await
}

/// Troca a pasta raiz das notas pela escolhida no seletor do sistema; o caminho fica no lado Rust.
/// `None` se cancelar.
#[tauri::command]
pub async fn escolher_pasta_notas(app: AppHandle, estado: State<'_, Estado>) -> R<Option<PastaNotas>> {
    estado.sessao()?;
    let (envio, recebimento) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Escolher a pasta das notas")
        .pick_folder(move |pasta| {
            let _ = envio.send(pasta);
        });
    let Some(pasta) = recebimento.await.map_err(texto)? else {
        return Ok(None);
    };
    let pasta = pasta.into_path().map_err(texto)?;
    arquivamento::definir(&estado, &pasta).await.map(Some)
}

/// Volta à pasta padrão das notas (spec 0009, R9).
#[tauri::command]
pub async fn voltar_pasta_notas_padrao(estado: State<'_, Estado>) -> R<PastaNotas> {
    arquivamento::voltar_ao_padrao(&estado).await
}

/// Abre a pasta raiz das notas no gerenciador de arquivos.
#[tauri::command]
pub async fn abrir_pasta_notas(estado: State<'_, Estado>) -> R<()> {
    arquivamento::abrir_no_sistema(&arquivamento::pasta_raiz_existente(&estado).await?)
}

/// Abre a pasta do emitente no ambiente (spec 0009, R10).
#[tauri::command]
pub async fn abrir_pasta_emitente(estado: State<'_, Estado>, empresa_id: i64, ambiente: Ambiente) -> R<()> {
    arquivamento::abrir_no_sistema(&arquivamento::pasta_do_emitente(&estado, empresa_id, ambiente).await?)
}

/// Abre a pasta do mês da nota (spec 0009, R10).
#[tauri::command]
pub async fn abrir_pasta_nota(estado: State<'_, Estado>, empresa_id: i64, nota_id: i64) -> R<()> {
    arquivamento::abrir_no_sistema(&arquivamento::pasta_da_nota(&estado, empresa_id, nota_id).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 0013, R7: o formulário do produto recebe as listas e o que cada CST pede.
    #[test]
    fn opcoes_da_tributacao() {
        let t = &opcoes_emissao()["tributacao"];
        assert_eq!(t["origens"].as_array().unwrap().len(), 9);
        assert_eq!(t["csosns"][0]["codigo"], "101");
        let vinte = &t["cstsIcms"][1];
        assert_eq!(
            (
                &vinte["codigo"],
                &vinte["aliquota"],
                &vinte["reducao"],
                &vinte["diferimento"],
                &vinte["exigeCbenef"]
            ),
            (
                &serde_json::json!("20"),
                &serde_json::json!("obrigatorio"),
                &serde_json::json!("obrigatorio"),
                &serde_json::json!("naoUsa"),
                &serde_json::json!(true)
            )
        );
        assert_eq!(t["cstsIbsCbs"][1]["exigeReducao"], true);
    }

    /// Spec 0013, CA18a: o aviso vai só com CRT 2 e 4.
    #[test]
    fn aviso_do_crt_sem_emissao() {
        let opcoes = opcoes_emissao();
        let avisos: Vec<_> = opcoes["crts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["codigo"].as_u64().unwrap(), c["aviso"].as_str()))
            .collect();
        let aviso = Some("o app ainda não emite com este CRT");
        assert_eq!(avisos, [(1, None), (2, aviso), (3, None), (4, aviso)]);
    }

    /// Spec 0015, R1: a dica da opção mostra o fim da dispensa no app, lido da constante.
    #[test]
    fn opcoes_trazem_o_fim_da_dispensa() {
        let d = &opcoes_emissao()["dispensaSimples"];
        assert_eq!(d["fim"], "2027-01-01T00:00:00-03:00");
        assert_eq!(d["ultimoDia"], "31/12/2026");
    }
}

// ---------------------------------------------------------------- exportar e importar empresas (spec 0021)

/// "Exportar…" (R1): monta e cifra o pacote das empresas marcadas e só então pede onde salvar, com
/// o nome sugerido. `false` se o operador cancelar o seletor. A senha não vai para log.
#[tauri::command]
pub async fn exportar_empresas(
    app: AppHandle,
    estado: State<'_, Estado>,
    ids: Vec<i64>,
    senha: String,
    confirmacao: String,
) -> R<bool> {
    let destino = |nome: &str| {
        // O comando roda fora da thread principal, onde o seletor bloqueante é permitido.
        app.dialog()
            .file()
            .set_title("Salvar a exportação de empresas")
            .set_file_name(nome)
            .add_filter("Exportação de empresas", &[EXTENSAO])
            .blocking_save_file()
            .and_then(|a| a.into_path().ok())
    };
    transferencia::exportar(&estado, &ids, senha, confirmacao, destino).await
}

/// "Importar empresas…" (R4): escolhe o `.nfeemp`. O caminho fica no lado Rust; a interface recebe
/// só o índice e o nome. `None` se cancelar.
#[tauri::command]
pub async fn escolher_arquivo_empresas(app: AppHandle, estado: State<'_, Estado>) -> R<Option<ArquivoEscolhido>> {
    estado.sessao()?;
    let (envio, recebimento) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Importar empresas")
        .add_filter("Exportação de empresas", &[EXTENSAO])
        .pick_file(move |a| {
            let _ = envio.send(a);
        });
    let Some(arquivo) = recebimento.await.map_err(texto)? else {
        return Ok(None);
    };
    let caminho = arquivo.into_path().map_err(texto)?;
    Ok(Some(certificados::registrar_arquivo(&estado, caminho)))
}

/// Decifra o arquivo escolhido com a senha da exportação e devolve a prévia (R4, R5).
#[tauri::command]
pub async fn abrir_arquivo_empresas(estado: State<'_, Estado>, arquivo: usize, senha: String) -> R<Vec<ItemPrevia>> {
    transferencia::abrir(&estado, arquivo, senha).await
}

/// "Importar" da prévia (R6, R9, R10): as empresas marcadas, pelo CNPJ.
#[tauri::command]
pub async fn importar_empresas(estado: State<'_, Estado>, cnpjs: Vec<String>) -> R<Vec<Importada>> {
    transferencia::importar(&estado, &cnpjs).await
}

/// "Cancelar" da prévia: descarta o pacote decifrado.
#[tauri::command]
pub fn cancelar_importacao_empresas(estado: State<'_, Estado>) {
    transferencia::cancelar_importacao(&estado);
}

/// "Conferir numeração" do emitente importado (R7, R8). Em Produção, o CNPJ digitado e as
/// pré-condições da ativação, com o status consultado agora; o CNPJ não vai para log nem auditoria.
#[tauri::command]
pub async fn conferir_numeracao(
    estado: State<'_, Estado>,
    empresa_id: i64,
    serie: u16,
    proximo_numero: u32,
    cnpj: String,
) -> R<Empresa> {
    transferencia::conferir_numeracao(
        &estado,
        empresa_id,
        Numeracao { serie, proximo_numero },
        &cnpj,
        cliente_sefaz,
    )
    .await
}
