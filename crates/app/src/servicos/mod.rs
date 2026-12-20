//! Serviços chamados pelos comandos do Tauri, um módulo por assunto. São funções `async` comuns
//! que recebem o [`crate::Estado`]; os erros já voltam como texto para o usuário.

pub mod ambiente;
pub mod arquivamento;
pub mod cadastros;
pub mod cancelamento;
pub mod carta_correcao;
pub mod certificados;
pub mod cofre;
pub mod consultas;
pub mod empresas;
pub mod exportar;
pub mod importacao;
pub mod notas;
pub mod status;
pub mod transferencia;
