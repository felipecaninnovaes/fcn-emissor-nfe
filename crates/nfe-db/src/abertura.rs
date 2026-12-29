//! Criar e abrir o banco cifrado (SQLCipher).
//!
//! Cópia de `nfse-db/src/abertura.rs` do Emissor de NFS-e (ADR 0007), sem a conversão de banco em
//! claro de versões anteriores: não existe banco legado da NF-e.
//!
//! O arquivo `emissor-nfe.db` inteiro é cifrado com uma chave derivada da senha mestra (ver
//! [`crate::cofre`]); o sal e os parâmetros do Argon2 ficam em `emissor-nfe.cofre`, ao lado do
//! banco, porque o banco não abre sem a chave.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use sqlx::ConnectOptions;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::cofre::{Cofre, caminho_cabecalho, gravar_cabecalho, ler_cabecalho};
use crate::{Banco, ErroBanco, Resultado};

/// Valor do `PRAGMA key` para uma chave bruta (sem o PBKDF2 do SQLCipher: a chave já vem do Argon2).
fn pragma_chave(chave_hex: &str) -> String {
    format!("\"x'{chave_hex}'\"")
}

/// Opções de conexão de um arquivo do banco, sem o log de instruções do sqlx: a chave vai no texto
/// do `PRAGMA key`, e o sqlx registra em aviso toda instrução lenta (mais de 1 s, com um disco
/// lento ou um antivírus segurando o arquivo), o que a mandaria para o arquivo de log.
fn opcoes_sem_log(caminho: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(caminho)
        .disable_statement_logging()
}

/// Inicializa o OpenSSL do SQLCipher sem registrar a limpeza dele no `atexit`; chamar antes da
/// primeira conexão.
///
/// Sem isso, o SQLCipher inicializa o OpenSSL na primeira chave que deriva, com a limpeza no
/// `atexit`. Cada thread que usou o OpenSSL (os workers do sqlx, que não são esperados ao fechar o
/// pool nem ao descartá-lo) roda um destrutor dele quando termina; se uma termina enquanto o `exit`
/// do processo faz a limpeza, os dois liberam a mesma memória e o processo cai com SIGSEGV ou
/// SIGABRT depois de ter feito tudo. Sem a limpeza, a memória fica para o sistema recolher na
/// saída. O `openssl-sys` inicializa assim mesmo (por isso ele, e não uma chamada própria); a
/// inicialização vale uma vez só, então esta precisa vir antes da do SQLCipher.
pub(crate) fn iniciar_openssl() {
    openssl_sys::init();
}

/// `criar`: só na criação do banco; ao abrir, um arquivo que falta não vira banco vazio.
pub(crate) fn opcoes_do_arquivo(caminho: &Path, chave_hex: Option<&str>, criar: bool) -> SqliteConnectOptions {
    iniciar_openssl();
    let opcoes = opcoes_sem_log(caminho)
        .create_if_missing(criar)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(10));
    match chave_hex {
        // O sqlx envia o `key` antes de qualquer outro pragma, como o SQLCipher exige.
        Some(chave) => opcoes.pragma("key", pragma_chave(chave)),
        None => opcoes,
    }
}

impl Banco {
    /// O cofre já existe (arquivo `.cofre` ao lado do banco)?
    pub async fn cofre_existe(caminho: PathBuf) -> Resultado<bool> {
        Ok(caminho_cabecalho(&caminho).exists())
    }

    /// Primeiro uso: cria o cofre com a senha mestra e o banco cifrado. Recusa se o cofre já existir
    /// (trocar a senha exigiria recifrar tudo).
    pub async fn criar_protegido(caminho: PathBuf, senha: String) -> Resultado<(Self, Cofre)> {
        // Assume o buffer da senha: zerado quando a derivação terminar.
        let senha = Zeroizing::new(senha);
        let (cofre, _) = tokio::task::spawn_blocking(move || Cofre::criar(&senha))
            .await
            .map_err(|e| ErroBanco::Regra(format!("falha ao criar o cofre: {e}")))??;
        Self::criar_com_cofre(caminho, cofre).await
    }

    /// Cofre com Argon2 leve, só para testes.
    #[cfg(any(test, feature = "teste"))]
    pub async fn criar_protegido_rapido(caminho: PathBuf, senha: &str) -> Resultado<(Self, Cofre)> {
        let (cofre, _) = Cofre::criar_com(senha, 1024, 1, 1)?;
        Self::criar_com_cofre(caminho, cofre).await
    }

    async fn criar_com_cofre(caminho: PathBuf, cofre: Cofre) -> Resultado<(Self, Cofre)> {
        if Self::cofre_existe(caminho.clone()).await? {
            return Err(ErroBanco::Regra(
                "o cofre já foi criado; use a senha mestra existente".into(),
            ));
        }
        if caminho.metadata().is_ok_and(|m| m.len() > 0) {
            return Err(ErroBanco::Regra(
                "existe um banco sem o arquivo emissor-nfe.cofre; restaure os dois arquivos juntos".into(),
            ));
        }
        let banco = Self::abrir_com_chave(caminho.clone(), cofre.chave_banco_hex(), true).await?;
        // O cabeçalho só vai para o disco com o banco já aberto e migrado.
        gravar_cabecalho(&caminho, cofre.cabecalho())?;
        banco.auditar("cofre_criado", None, None).await?;
        Ok((banco, cofre))
    }

    /// Abre o banco com a senha mestra.
    pub async fn abrir_protegido(caminho: PathBuf, senha: String) -> Resultado<(Self, Cofre)> {
        let senha = Zeroizing::new(senha);
        let cabecalho = match ler_cabecalho(&caminho)? {
            // Com o cofre e sem o banco, abrir criaria um banco vazio.
            Some(_) if !caminho.metadata().is_ok_and(|m| m.len() > 0) => {
                return Err(ErroBanco::Regra(
                    "o arquivo emissor-nfe.db não está ao lado do emissor-nfe.cofre (ou está vazio); restaure \
                     os dois arquivos juntos"
                        .into(),
                ));
            }
            Some(c) => c,
            None => return Err(ErroBanco::NaoEncontrado("cofre")),
        };
        let cofre = tokio::task::spawn_blocking(move || Cofre::abrir(&senha, &cabecalho))
            .await
            .map_err(|e| ErroBanco::Regra(format!("falha ao abrir o cofre: {e}")))??;
        let banco = Self::abrir_com_chave(caminho, cofre.chave_banco_hex(), false).await?;
        Ok((banco, cofre))
    }

    /// Abre (ou, com `criar`, cria) o arquivo cifrado com a chave do cofre e aplica as migrações.
    pub(crate) async fn abrir_com_chave(caminho: PathBuf, chave: Zeroizing<String>, criar: bool) -> Resultado<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(opcoes_do_arquivo(&caminho, Some(&chave), criar))
            .await
            .map_err(erro_ao_abrir)?;
        // Chave errada só aparece na primeira leitura.
        if let Err(e) = sqlx::query("SELECT count(*) FROM sqlite_master").fetch_one(&pool).await {
            pool.close().await;
            return Err(erro_ao_abrir(e));
        }
        let banco = Self::com_pool_de_arquivo(pool);
        banco.preparar().await?;
        Ok(banco)
    }
}

/// Código do SQLite para "o arquivo não é um banco": com o SQLCipher, é a chave que não confere.
const SQLITE_NOTADB: &str = "26";

/// Só a chave que não confere vira a mensagem da senha mestra; disco cheio, arquivo preso ou sem
/// permissão aparecem como são, para o operador não procurar o problema no lugar errado.
fn erro_ao_abrir(e: sqlx::Error) -> ErroBanco {
    if e.as_database_error().and_then(|d| d.code()).as_deref() == Some(SQLITE_NOTADB) {
        ErroBanco::Regra(
            "o banco não abriu com esta senha mestra; o arquivo emissor-nfe.cofre pode ser de outro banco".into(),
        )
    } else {
        ErroBanco::Regra(format!("não foi possível abrir o banco: {e}"))
    }
}
