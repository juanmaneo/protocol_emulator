// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use protocol_emulator::asm::assemble;
use protocol_emulator::brick::Brick;

#[test]
fn cpu_store_and_load_observe_the_shared_sram_word() {
    let program = assemble("ldi r1, 0xA5\nst r1, 3\nld r2, 3\nloop: jmp loop")
        .expect("program assembles")
        .iter()
        .map(|instruction| instruction.word)
        .collect::<Vec<_>>();
    let mut brick = Brick::new();
    brick
        .load(&program)
        .expect("program fits instruction memory");

    for _ in 0..80 {
        brick.step().expect("program runs without a trap");
    }

    assert_eq!(brick.word(3), 0xA5, "CPU store updates the shared SRAM");
    assert_eq!(brick.cpu().reg(2), 0xA5, "CPU load reads the stored word");
}
