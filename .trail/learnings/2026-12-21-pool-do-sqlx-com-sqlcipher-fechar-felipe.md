---
title: "Pool do sqlx com SQLCipher: fechar precisa de uma conexão sozinha no fim, e o OpenSSL não pode limpar no atexit"
author: Felipe
date: 2026-12-21
branch: fix/wal-ao-fechar-o-banco
id: l-0cf78a3d
scope: repo
status: active
src: agent
touches:
  - crates/nfe-db/src/lib.rs
  - crates/nfe-db/src/abertura.rs
---

## Decided
- `Banco::fechar` fecha o pool e depois abre e fecha uma conexão sozinha no arquivo. O `close` do pool do sqlx 0.8 deixa a conexão recém-liberada fechar numa tarefa à parte, junto com as ociosas; no WAL cada conexão segura trava compartilhada e o `sqlite3_close` só faz checkpoint e apaga o `-wal` com a exclusiva, então nenhuma fazia (~2 em 3). A conexão sozinha do fim faz.
- O OpenSSL é inicializado por `openssl_sys::init()` (que usa `OPENSSL_INIT_NO_ATEXIT`) antes da primeira conexão. Senão o SQLCipher o inicializa com limpeza no `atexit`, e um worker do sqlx (thread solta) terminando durante o `exit` cruza o destrutor por thread do OpenSSL com o `OPENSSL_cleanup`: SIGSEGV/SIGABRT depois de os testes passarem.

## Tried and ruled out
- Esperar o `-wal` sumir no teste (até 30 s): ele nunca some sozinho; não é atraso, é a corrida dos fechamentos.
- Flavor `multi_thread` no teste: não muda nada.
- Reproduzir a queda na saída descartando um pool e dormindo antes do `exit`: ~1 em 200. O que pega é a barreira com threads que leem pelo SQLCipher via FFI e terminam escalonadas nos primeiros ~300 µs do `exit`.

## Watch out
- Uma inicialização do OpenSSL vale uma vez: `iniciar_openssl` tem de vir antes de qualquer uso do SQLCipher (está em `opcoes_do_arquivo` e `em_memoria`).

In the code: crates/nfe-db/src/lib.rs (`fechar`, testes `fechar_deixa_tudo_no_arquivo_do_banco` e `processo_sai_com_o_banco_aberto`), crates/nfe-db/src/abertura.rs (`iniciar_openssl`).
