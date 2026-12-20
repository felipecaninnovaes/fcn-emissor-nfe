//! Migração já publicada nunca muda, nem num comentário: o sqlx guarda o checksum (SHA-384) do
//! arquivo inteiro no banco e recusa abrir o banco quando o arquivo difere do aplicado ("migration N
//! was previously applied but has been modified"). Este teste trava o checksum de cada migração;
//! mudança no banco é sempre uma migração nova.

use sqlx::migrate::Migrator;

static MIGRACOES: Migrator = sqlx::migrate!("./migrations");

/// Versão e SHA-384 de cada migração publicada, na ordem.
const PUBLICADAS: &[(i64, &str)] = &[
    (
        1,
        "ea2eb9dcacf5754764e56a1d71cbc62734ac1fa7c0badfb9bf833f8a5e512ca33ad63d31495bd804ae28d57914760fbc",
    ),
    (
        2,
        "e64addb03080b05982f2013d1cdc81171b52910c7b7b424a09685f6e25ddc862e716aaff2375b9e63ba951393acc93f9",
    ),
    (
        3,
        "bab6e8dd770c145d271d4fb826a1b3396e0e155d2626004bdbbe7b92fc3a7359f06bee292ebffb3bc3f072aa2c209ee9",
    ),
    (
        4,
        "6e795f76e771732d30c2f4040886f8ef5168cb2cd87aecac0f5934007c49883db5618c1e48387bbdb52dd95bd6f39ac9",
    ),
    (
        5,
        "dd8da1f964d8b7f7da4f0f49dfd5a1b4f3db0cc476a023396dcaf52246b2b7270554a8307d21b19ec945782e41c39999",
    ),
    (
        6,
        "e525340143de190311bfb82fa2bdced3fb805d730e2dc071f6f90a0a5696abe676a2bcc67af2adb75d7f348d59ff8519",
    ),
    (
        7,
        "11a360d1674f59188afc4311712783c8eefc9d4a0c7f83266f7010f7f8b94e889f85e415afc8721590ea09e636dcb7b6",
    ),
    (
        8,
        "3b360e2d6a9dd1f7dcc0241bfe07c715f8a7f076a3b6c87507320274a66a6a629f70fd43f5f4ada89267f5fdd3c11ea3",
    ),
    (
        9,
        "675ac7b2a4608642570f574d322dbe68a3923c6f9164318ac1cb1ba94f73310d5a2de96de8a46b78bc588bdb65011a18",
    ),
    (
        10,
        "6a2602df5a1de6df0daa7fb98098a97723d81c960f01c17e89c65a2fd4eb5982ee2d2524f6e5d29b5c32ec8d9b7716e7",
    ),
    (
        11,
        "7c32fe341081df1d92bc3846dae514df2560feff8d4b9eb23af59690e5a74686e307dc36d0fd1c05dbebf500fc8372ac",
    ),
    (
        12,
        "82201d8be946c6665dac83f18c3414ea26ab4c2b85dc80d026e82ebf93aa0488b5c0e57356aa60235b1631a310f58af5",
    ),
    (
        13,
        "1eceed69eb0ac1b8c44a04e674140259379f9f7e9e3cea9aef366bc36a787c76ab2c23f7723a74c40217247e4bf57c03",
    ),
    // A primeira linha cita "spec 0014", o número que a spec 0015 tinha quando a migração foi
    // aplicada pela primeira vez; fica assim para sempre.
    (
        14,
        "1fb26ff0738bda0bf57f0a2e53f0b3b71297c225e4eeda6146c86946d086eb7ac2f7bf6550301671db1f83b985c42d08",
    ),
    (
        15,
        "4742e06b5538ec8ed3b6cf8c16c80d128f1e59d214f1ca9d01749af763fe679bfd90a9b499bd15d5c0e06e5a351b0f69",
    ),
    (
        16,
        "76d218d2885af6d4f4e567ed9752a116ce71a5e0333de61f591e0499493a8ea0cd1fb75cc508347a8f32821d2efa3931",
    ),
];

#[test]
fn migracoes_publicadas_nao_mudam() {
    let atuais: Vec<(i64, String)> = MIGRACOES
        .iter()
        .take(PUBLICADAS.len())
        .map(|m| (m.version, hex::encode(&*m.checksum)))
        .collect();
    let esperadas: Vec<(i64, String)> = PUBLICADAS.iter().map(|(v, c)| (*v, (*c).to_owned())).collect();
    assert_eq!(
        atuais, esperadas,
        "uma migração publicada mudou; volte o arquivo ao conteúdo original e crie uma migração nova"
    );
    // Toda migração nova entra nesta lista quando é publicada.
    assert_eq!(
        MIGRACOES.iter().count(),
        PUBLICADAS.len(),
        "acrescente a migração nova em PUBLICADAS"
    );
}
