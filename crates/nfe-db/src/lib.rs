//! Banco local (SQLite cifrado com SQLCipher) do Emissor de NF-e: cofre dos certificados,
//! empresas e auditoria.
//!
//! Copiado do `nfse-db` do Emissor de NFS-e (ADR 0004 e ADR 0007). Um arquivo por máquina; as
//! migrações ficam em `migrations/` e rodam ao abrir o banco.

mod abertura;
pub mod ambiente;
pub mod busca;
pub mod cancelamentos;
pub mod cartas_correcao;
pub mod certificados;
pub mod cofre;
pub mod destinatarios;
pub mod empresas;
pub mod importacao;
pub mod notas;
pub mod numeracao;
pub mod pacote;
pub mod produtos;
pub mod responsavel;
pub mod transferencia;

use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{ConnectOptions, Connection, Row, SqlitePool};

pub use cofre::{CabecalhoCofre, Cofre, ErroCofre};

#[derive(Debug, thiserror::Error)]
pub enum ErroBanco {
    #[error("erro no banco de dados: {0}")]
    Sql(#[from] sqlx::Error),
    #[error("erro ao migrar o banco: {0}")]
    Migracao(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Cofre(#[from] ErroCofre),
    #[error(transparent)]
    Certificado(#[from] nfe_cert::ErroCertificado),
    #[error(transparent)]
    Cadastro(#[from] nfe_core::ErroCadastro),
    /// CNPJ que já tem cadastro: a interface oferece editar (ou reativar) o existente.
    #[error("a empresa {cnpj} já está cadastrada{}; abra o cadastro existente", if *ativa { "" } else { " (desativada)" })]
    EmpresaJaCadastrada { id: i64, cnpj: String, ativa: bool },
    #[error("dado gravado inválido ({0}); o banco pode ter sido alterado fora do sistema")]
    DadoInvalido(String),
    #[error("{0}")]
    Regra(String),
    /// Falha de arquivo (cabeçalho do cofre); `contexto` diz o que se fazia.
    #[error("{contexto}: {erro}")]
    Arquivo {
        contexto: &'static str,
        erro: std::io::Error,
    },
    #[error("{0} não encontrado(a)")]
    NaoEncontrado(&'static str),
}

pub type Resultado<T> = Result<T, ErroBanco>;

/// Momento atual no formato das datas gravadas no banco (ver [`data_gravada`]).
pub fn agora() -> String {
    data_gravada(chrono::Utc::now())
}

/// Formato único das datas gravadas: RFC 3339 em UTC, com segundos e `Z` (`2026-11-10T12:00:00Z`).
pub fn data_gravada(momento: chrono::DateTime<chrono::Utc>) -> String {
    momento.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[derive(Clone)]
pub struct Banco {
    pool: SqlitePool,
    /// Banco em arquivo (não em memória): ao fechar, o `-wal` tem de ser incorporado ao `.db`.
    em_arquivo: bool,
}

impl Banco {
    /// Banco temporário em memória (testes). Sem cifra: não há arquivo.
    pub async fn em_memoria() -> Resultado<Self> {
        abertura::iniciar_openssl();
        let opcoes = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        // Uma conexão só: cada conexão em memória seria um banco diferente.
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opcoes).await?;
        let banco = Self::com_pool(pool);
        banco.preparar().await?;
        Ok(banco)
    }

    pub(crate) fn com_pool(pool: SqlitePool) -> Self {
        Self {
            pool,
            em_arquivo: false,
        }
    }

    /// Como [`Banco::com_pool`], para o pool de um arquivo do banco.
    pub(crate) fn com_pool_de_arquivo(pool: SqlitePool) -> Self {
        Self { pool, em_arquivo: true }
    }

    /// Migrações pendentes.
    pub(crate) async fn preparar(&self) -> Resultado<()> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }

    /// Fecha as conexões (e com elas o acesso ao arquivo cifrado). Num banco em arquivo, só volta
    /// com o `-wal` incorporado ao `.db` e apagado, para quem copiar o `.db` logo depois levar tudo.
    ///
    /// O `close` do pool não basta. A conexão que acabou de ser liberada volta ao pool numa tarefa
    /// à parte do sqlx; com o pool já fechado, ela se fecha ali, ao mesmo tempo que o `close` fecha
    /// as ociosas. No modo WAL cada conexão aberta segura uma trava compartilhada no `.db`, e quem
    /// fecha só faz o checkpoint e apaga o `-wal` se conseguir a trava exclusiva: fechando juntas,
    /// nenhuma consegue, e o `-wal` fica no disco com dados que o `.db` ainda não tem. Por isso,
    /// depois do `close` (que espera todas fecharem), uma conexão abre o arquivo sozinha e fecha:
    /// sendo a única, ela faz o checkpoint e apaga o `-wal` e o `-shm`.
    pub async fn fechar(&self) {
        self.pool.close().await;
        if !self.em_arquivo {
            return;
        }
        let opcoes = self.pool.connect_options().as_ref().clone().create_if_missing(false);
        // Falhar aqui não perde nada: o `-wal` fica e o SQLite o incorpora na próxima abertura.
        if let Ok(conexao) = opcoes.connect().await {
            let _ = conexao.close().await;
        }
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Transação que já começa com a trava de escrita (`BEGIN IMMEDIATE`). Com `DEFERRED`, a que lê
    /// e depois grava falha com `SQLITE_BUSY` se outra conexão gravar no meio, sem esperar o
    /// `busy_timeout`.
    pub(crate) async fn transacao(&self) -> Resultado<sqlx::Transaction<'static, sqlx::Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    /// Preferência gravada no banco.
    pub async fn configuracao(&self, chave: &str) -> Resultado<Option<String>> {
        Ok(sqlx::query("SELECT valor FROM configuracao WHERE chave = ?")
            .bind(chave)
            .fetch_optional(&self.pool)
            .await?
            .map(|r| r.get(0)))
    }

    pub async fn definir_configuracao(&self, chave: &str, valor: &str) -> Resultado<()> {
        if chave == "cofre" {
            return Err(ErroBanco::Regra("chave reservada".into()));
        }
        sqlx::query("INSERT INTO configuracao (chave, valor) VALUES (?, ?) ON CONFLICT (chave) DO UPDATE SET valor = excluded.valor")
            .bind(chave)
            .bind(valor)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Apaga a preferência, que volta ao padrão de quem a lê. Chave ausente não é erro.
    pub async fn remover_configuracao(&self, chave: &str) -> Resultado<()> {
        if chave == "cofre" {
            return Err(ErroBanco::Regra("chave reservada".into()));
        }
        sqlx::query("DELETE FROM configuracao WHERE chave = ?")
            .bind(chave)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Cofre com Argon2 leve para os testes dos crates que usam o banco em memória. Não grava
    /// o cabeçalho: quem precisa de arquivo usa [`Banco::criar_protegido_rapido`].
    #[cfg(any(test, feature = "teste"))]
    pub async fn criar_cofre_rapido(&self, senha: &str) -> Resultado<Cofre> {
        let (cofre, _) = Cofre::criar_com(senha, 1024, 1, 1)?;
        Ok(cofre)
    }

    pub async fn auditar(&self, acao: &str, empresa_id: Option<i64>, detalhe: Option<&str>) -> Resultado<()> {
        sqlx::query("INSERT INTO auditoria (quando, acao, empresa_id, detalhe) VALUES (?, ?, ?, ?)")
            .bind(agora())
            .bind(acao)
            .bind(empresa_id)
            .bind(detalhe)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Últimas ações registradas (mais recentes primeiro).
    pub async fn auditoria(&self, limite: i64) -> Resultado<Vec<(String, String, Option<i64>, Option<String>)>> {
        let linhas = sqlx::query("SELECT quando, acao, empresa_id, detalhe FROM auditoria ORDER BY id DESC LIMIT ?")
            .bind(limite)
            .fetch_all(&self.pool)
            .await?;
        Ok(linhas
            .into_iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
            .collect())
    }
}

/// Registra na auditoria dentro da transação, para a ação e o registro irem juntos.
pub(crate) async fn auditar_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    acao: &str,
    empresa_id: i64,
    detalhe: &str,
) -> Resultado<()> {
    auditar_opcional_em(tx, acao, Some(empresa_id), detalhe).await
}

/// Como [`auditar_em`], para ações que não são de um emitente (ex.: responsável técnico).
pub(crate) async fn auditar_opcional_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    acao: &str,
    empresa_id: Option<i64>,
    detalhe: &str,
) -> Resultado<()> {
    sqlx::query("INSERT INTO auditoria (quando, acao, empresa_id, detalhe) VALUES (?, ?, ?, ?)")
        .bind(agora())
        .bind(acao)
        .bind(empresa_id)
        .bind(detalhe)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use sha2::{Digest, Sha256};

    fn pasta_temp(nome: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nfe-db-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// O arquivo que o fechamento do banco apaga já sumiu? No Windows, o arquivo apagado pelo
    /// SQLite segue visível enquanto outro processo (o antivírus do runner) o mantém aberto, e some
    /// quando ele o solta: lá espera até 30 s. Nos outros sistemas, confere na hora.
    fn sumiu(caminho: &std::path::Path) -> bool {
        #[cfg(windows)]
        for _ in 0..600 {
            if !caminho.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        !caminho.exists()
    }

    fn sha256(caminho: &std::path::Path) -> Vec<u8> {
        Sha256::digest(std::fs::read(caminho).unwrap()).to_vec()
    }

    /// CA1: pasta vazia → os dois arquivos existem e o `.db` não abre sem a chave.
    #[tokio::test]
    async fn cria_arquivos_cifrados() {
        let dir = pasta_temp("cifrado");
        let caminho = dir.join("emissor-nfe.db");
        assert!(!Banco::cofre_existe(caminho.clone()).await.unwrap());
        let (banco, cofre) = Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra")
            .await
            .unwrap();
        banco
            .definir_configuracao("marca", "texto-secreto-no-banco")
            .await
            .unwrap();
        let blob = cofre.cifrar(b"x", "c").unwrap();
        assert_eq!(banco.auditoria(10).await.unwrap()[0].1, "cofre_criado");
        banco.fechar().await;

        assert!(caminho.exists());
        assert!(dir.join("emissor-nfe.cofre").exists());
        assert!(Banco::cofre_existe(caminho.clone()).await.unwrap());
        assert!(matches!(
            Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra").await,
            Err(ErroBanco::Regra(_))
        ));
        // Nada legível no arquivo, nem no WAL.
        for arquivo in ["emissor-nfe.db", "emissor-nfe.db-wal"] {
            if let Ok(bytes) = std::fs::read(dir.join(arquivo)) {
                assert!(!bytes.starts_with(b"SQLite format 3"), "{arquivo} em claro");
                assert!(
                    !bytes.windows(22).any(|w| w == b"texto-secreto-no-banco"),
                    "{arquivo} legível"
                );
            }
        }
        // Sem a chave, o SQLCipher recusa.
        let sem_chave = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::new().filename(&caminho).read_only(true))
            .await
            .unwrap();
        assert!(
            sqlx::query("SELECT count(*) FROM sqlite_master")
                .fetch_one(&sem_chave)
                .await
                .is_err()
        );
        sem_chave.close().await;

        let (banco, reaberto) = Banco::abrir_protegido(caminho.clone(), "senha-mestra".into())
            .await
            .unwrap();
        assert_eq!(reaberto.decifrar(&blob, "c").unwrap().as_slice(), b"x");
        assert_eq!(
            banco.configuracao("marca").await.unwrap().as_deref(),
            Some("texto-secreto-no-banco")
        );
        banco.fechar().await;
        // No Windows o -wal/-shm pode continuar preso por alguns instantes; limpeza é só cortesia.
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CA2: senha errada → "senha mestra incorreta" e os dois arquivos intactos.
    #[tokio::test]
    async fn senha_errada_mantem_arquivos() {
        let dir = pasta_temp("senha-errada");
        let caminho = dir.join("emissor-nfe.db");
        let (banco, _) = Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra")
            .await
            .unwrap();
        banco.fechar().await;
        // `fechar` já incorporou o `-wal` ao `.db`: o hash é o do arquivo quieto.
        assert!(sumiu(&dir.join("emissor-nfe.db-wal")), "o WAL não foi fechado");
        let cofre = dir.join("emissor-nfe.cofre");
        let antes = (sha256(&caminho), sha256(&cofre));

        let erro = Banco::abrir_protegido(caminho.clone(), "outra-senha!".into())
            .await
            .err()
            .expect("não pode abrir");
        assert!(matches!(erro, ErroBanco::Cofre(ErroCofre::SenhaIncorreta)));
        assert_eq!(erro.to_string(), "senha mestra incorreta");
        assert_eq!((sha256(&caminho), sha256(&cofre)), antes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `fechar` só volta com o `-wal` incorporado ao `.db` e apagado: quem copia só o `.db` (e o
    /// `.cofre`) logo depois leva tudo. Uma conexão recém-liberada fecha ao mesmo tempo que as
    /// ociosas, e então nenhuma fazia o checkpoint; a corrida perde em cerca de 2 de cada 3
    /// aberturas, daí as repetições.
    #[tokio::test]
    async fn fechar_deixa_tudo_no_arquivo_do_banco() {
        let dir = pasta_temp("fechar-wal");
        for i in 0..5 {
            let caminho = dir.join(format!("b{i}.db"));
            let (banco, _) = Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra")
                .await
                .unwrap();
            banco
                .definir_configuracao("marca", &format!("valor-{i}"))
                .await
                .unwrap();
            banco.fechar().await;
            for sufixo in ["-wal", "-shm"] {
                let mut extra = caminho.clone().into_os_string();
                extra.push(sufixo);
                assert!(
                    sumiu(std::path::Path::new(&extra)),
                    "abertura {i}: o {sufixo} ficou depois de fechar"
                );
            }

            // Só o `.db` e o `.cofre`, em outra pasta: o valor gravado tem de estar lá.
            let copia = dir.join(format!("copia{i}"));
            std::fs::create_dir_all(&copia).unwrap();
            std::fs::copy(&caminho, copia.join("b.db")).unwrap();
            std::fs::copy(dir.join(format!("b{i}.cofre")), copia.join("b.cofre")).unwrap();
            let (copiado, _) = Banco::abrir_protegido(copia.join("b.db"), "senha-mestra".into())
                .await
                .unwrap();
            assert_eq!(copiado.configuracao("marca").await.unwrap(), Some(format!("valor-{i}")));
            copiado.fechar().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CA3: senha curta ou previsível → criação recusada com mensagem, nada é criado.
    #[tokio::test]
    async fn senha_curta_ou_previsivel() {
        let dir = pasta_temp("senha-fraca");
        let caminho = dir.join("emissor-nfe.db");
        for (senha, trecho) in [("curta-123", "muito curta"), ("1234567890", "fácil de adivinhar")] {
            let erro = Banco::criar_protegido(caminho.clone(), senha.into())
                .await
                .err()
                .expect("deve recusar");
            assert!(erro.to_string().contains(trecho), "{senha}: {erro}");
        }
        assert!(!caminho.exists());
        assert!(!dir.join("emissor-nfe.cofre").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cofre_sem_banco_recusa() {
        let dir = pasta_temp("sem-banco");
        let (banco, _) = Banco::criar_protegido_rapido(dir.join("emissor-nfe.db"), "senha-mestra")
            .await
            .unwrap();
        banco.fechar().await;
        // Só o .cofre numa pasta sem o banco (no Windows, o banco recém-fechado pode seguir preso).
        let outra = dir.join("so-o-cofre");
        std::fs::create_dir_all(&outra).unwrap();
        std::fs::copy(dir.join("emissor-nfe.cofre"), outra.join("emissor-nfe.cofre")).unwrap();
        let caminho = outra.join("emissor-nfe.db");
        let erro = Banco::abrir_protegido(caminho.clone(), "senha-mestra".into())
            .await
            .err()
            .expect("não pode abrir");
        assert!(erro.to_string().contains("emissor-nfe.db"), "{erro}");
        assert!(!caminho.exists(), "não cria banco vazio");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn banco_sem_cofre_nao_e_recriado() {
        let dir = pasta_temp("sem-cofre");
        let caminho = dir.join("emissor-nfe.db");
        std::fs::write(&caminho, b"qualquer coisa").unwrap();
        assert!(matches!(
            Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra").await,
            Err(ErroBanco::Regra(_))
        ));
        assert!(matches!(
            Banco::abrir_protegido(caminho.clone(), "senha-mestra".into()).await,
            Err(ErroBanco::NaoEncontrado("cofre"))
        ));
        assert_eq!(std::fs::read(&caminho).unwrap(), b"qualquer coisa");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn transacao_imediata_espera_a_outra_gravar() {
        let dir = pasta_temp("imediata");
        let (banco, _) = Banco::criar_protegido_rapido(dir.join("emissor-nfe.db"), "senha-mestra")
            .await
            .unwrap();
        // Duas transações que leem e depois gravam: com DEFERRED, a segunda falharia com SQLITE_BUSY.
        let tarefas: Vec<_> = (0..4)
            .map(|i| {
                let banco = banco.clone();
                tokio::spawn(async move {
                    let mut tx = banco.transacao().await?;
                    let n: i64 = sqlx::query("SELECT count(*) FROM configuracao")
                        .fetch_one(&mut *tx)
                        .await?
                        .get(0);
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    sqlx::query("INSERT INTO configuracao (chave, valor) VALUES (?, ?)")
                        .bind(format!("t{i}"))
                        .bind(n.to_string())
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await?;
                    Ok::<_, ErroBanco>(())
                })
            })
            .collect();
        for t in tarefas {
            t.await.unwrap().unwrap();
        }
        banco.fechar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Variável que faz de [`filho_sai_com_o_banco_aberto`] o processo filho de
    /// [`processo_sai_com_o_banco_aberto`]; guarda a pasta do banco.
    const FILHO_SAIDA: &str = "NFE_DB_TESTE_FILHO_SAIDA";

    /// O processo termina com threads que usaram o banco cifrado ainda terminando, como os workers
    /// do sqlx de um pool descartado sem fechar: cada uma usou o OpenSSL (via SQLCipher) e ainda
    /// roda o destrutor por thread dele quando o `exit` do processo chega. Se o OpenSSL tiver
    /// registrado a limpeza no `atexit`, as duas coisas liberam a mesma memória e o processo cai
    /// (SIGSEGV ou SIGABRT) depois de os testes passarem. Sem a correção, quase toda rodada derruba
    /// algum dos filhos.
    #[test]
    fn processo_sai_com_o_banco_aberto() {
        let dir = pasta_temp("saida");
        let caminho = dir.join("emissor-nfe.db");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (banco, _) = rt
            .block_on(Banco::criar_protegido_rapido(caminho.clone(), "senha-mestra"))
            .unwrap();
        rt.block_on(banco.fechar());
        let exe = std::env::current_exe().unwrap();
        for i in 0..40 {
            let saida = std::process::Command::new(&exe)
                .args([
                    "--exact",
                    "testes::filho_sai_com_o_banco_aberto",
                    "--ignored",
                    "--test-threads=1",
                    "-q",
                ])
                .env(FILHO_SAIDA, &dir)
                .output()
                .unwrap();
            assert!(
                saida.status.success(),
                "o filho {i} caiu ao sair: {:?}\n{}",
                saida.status,
                String::from_utf8_lossy(&saida.stderr)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Filho de [`processo_sai_com_o_banco_aberto`]; sem a variável, não faz nada. Abre o banco
    /// como o app e, depois, várias threads leem o arquivo cifrado direto pelo SQLCipher (usando o
    /// OpenSSL, como os workers do sqlx) e terminam no mesmo instante em que o processo sai.
    #[test]
    #[ignore = "processo filho de processo_sai_com_o_banco_aberto"]
    fn filho_sai_com_o_banco_aberto() {
        let Some(dir) = std::env::var_os(FILHO_SAIDA) else {
            return;
        };
        let caminho = std::path::Path::new(&dir).join("emissor-nfe.db");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (banco, cofre) = rt
            .block_on(Banco::abrir_protegido(caminho.clone(), "senha-mestra".into()))
            .unwrap();
        rt.block_on(banco.fechar());
        drop(rt);

        let arquivo = std::ffi::CString::new(caminho.to_str().unwrap()).unwrap();
        let sql = std::ffi::CString::new(format!(
            "PRAGMA key = \"x'{}'\"; SELECT count(*) FROM configuracao;",
            cofre.chave_banco_hex().as_str()
        ))
        .unwrap();
        let threads: u64 = 32;
        let largada = std::sync::Arc::new(std::sync::Barrier::new(threads as usize + 1));
        let falhou = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        for k in 0..threads {
            let (arquivo, sql) = (arquivo.clone(), sql.clone());
            let (largada, falhou) = (largada.clone(), falhou.clone());
            std::thread::spawn(move || {
                if !ler_pelo_sqlcipher(&arquivo, &sql) {
                    falhou.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                // Sem pânico antes daqui: a thread que não chegasse prenderia as outras.
                largada.wait();
                // Cada thread termina num ponto dos primeiros ~300 µs do `exit`, onde o OpenSSL
                // faz a limpeza: em algum deles os dois se cruzam.
                let fim = std::time::Instant::now() + std::time::Duration::from_micros(k * 10);
                while std::time::Instant::now() < fim {
                    std::hint::spin_loop();
                }
            });
        }
        largada.wait();
        std::process::exit(if falhou.load(std::sync::atomic::Ordering::SeqCst) {
            2
        } else {
            0
        });
    }

    /// Abre o arquivo com o SQLCipher nesta thread, lê e fecha; `false` se algo falhou.
    fn ler_pelo_sqlcipher(arquivo: &std::ffi::CStr, sql: &std::ffi::CStr) -> bool {
        use libsqlite3_sys as ffi;
        let mut conexao = std::ptr::null_mut();
        // SAFETY: ponteiros válidos durante as chamadas; a conexão aberta é fechada no fim.
        unsafe {
            let aberta = ffi::sqlite3_open_v2(
                arquivo.as_ptr(),
                &mut conexao,
                ffi::SQLITE_OPEN_READWRITE,
                std::ptr::null(),
            );
            let lida = aberta == ffi::SQLITE_OK
                && ffi::sqlite3_busy_timeout(conexao, 10_000) == ffi::SQLITE_OK
                && ffi::sqlite3_exec(conexao, sql.as_ptr(), None, std::ptr::null_mut(), std::ptr::null_mut())
                    == ffi::SQLITE_OK;
            let fechada = ffi::sqlite3_close(conexao) == ffi::SQLITE_OK;
            lida && fechada
        }
    }

    #[tokio::test]
    async fn remover_configuracao() {
        let banco = Banco::em_memoria().await.unwrap();
        banco.definir_configuracao("pasta_notas", r"D:\Notas").await.unwrap();
        banco.definir_configuracao("outra", "fica").await.unwrap();
        banco.remover_configuracao("pasta_notas").await.unwrap();
        assert_eq!(banco.configuracao("pasta_notas").await.unwrap(), None);
        assert_eq!(banco.configuracao("outra").await.unwrap().as_deref(), Some("fica"));
        // Chave ausente: nada a remover, sem erro.
        banco.remover_configuracao("pasta_notas").await.unwrap();
        assert!(matches!(
            banco.remover_configuracao("cofre").await,
            Err(ErroBanco::Regra(_))
        ));
    }

    #[tokio::test]
    async fn cabecalho_de_outro_banco_nao_abre() {
        let dir = pasta_temp("outro");
        let (a, _) = Banco::criar_protegido_rapido(dir.join("a.db"), "senha-mestra")
            .await
            .unwrap();
        a.fechar().await;
        let (b, _) = Banco::criar_protegido_rapido(dir.join("b.db"), "senha-mestra")
            .await
            .unwrap();
        b.fechar().await;
        std::fs::copy(dir.join("b.cofre"), dir.join("a.cofre")).unwrap();
        assert!(matches!(
            Banco::abrir_protegido(dir.join("a.db"), "senha-mestra".into()).await,
            Err(ErroBanco::Regra(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
