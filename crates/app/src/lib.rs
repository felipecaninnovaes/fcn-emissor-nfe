//! Biblioteca do app desktop do Emissor de NF-e: estado da sessão e serviços chamados pelos
//! comandos do Tauri (`src/main.rs`). Nada aqui depende da janela, para os testes rodarem sem ela
//! (spec 0002, R13; ADR 0007).

pub mod cep;
pub mod cnpj;
pub mod csv_produtos;
pub mod emissao;
pub mod estado;
pub mod instancia;
pub mod janela;
pub mod pasta_dados;
pub mod pasta_notas;
pub mod raizes;
pub mod registro;
pub mod servicos;
pub mod xsd;

pub use estado::{COFRE_BLOQUEADO, Estado, Sessao};

/// Resultado dos serviços: o erro já é o texto que vai para o usuário.
pub type R<T> = Result<T, String>;

pub fn texto<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}
