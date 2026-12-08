use ckb_vm::{
    DefaultMachineRunner, Error, ISA_A, ISA_B, ISA_IMC, SupportMachine, machine::VERSION2,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
pub mod machine_build;

#[cfg(has_asm)]
#[test]
pub fn test_asm_pause() {
    let expect_cycles = {
        let mut machine = machine_build::asm(
            "tests/programs/pause_resume",
            vec![],
            VERSION2,
            ISA_IMC | ISA_A | ISA_B,
        );
        machine.run().unwrap();
        machine.machine.cycles()
    };

    let mut machine = machine_build::asm(
        "tests/programs/pause_resume",
        vec![],
        VERSION2,
        ISA_IMC | ISA_A | ISA_B,
    );
    let branch_pause_cnt = Arc::new(AtomicU32::new(0));
    let branch_pause_cnt_jh = branch_pause_cnt.clone();

    let signal = machine.machine.pause();
    let jh = std::thread::spawn(move || {
        loop {
            let result = machine.run();
            if result == Err(Error::Pause) {
                branch_pause_cnt_jh.fetch_add(1, Ordering::SeqCst);
                continue;
            } else {
                assert!(result.is_ok());
                assert_eq!(result.unwrap(), 0);
                assert_eq!(machine.machine.cycles(), expect_cycles);
                break;
            }
        }
    });
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        signal.interrupt()
    }
    jh.join().unwrap();
    assert_eq!(branch_pause_cnt.load(Ordering::SeqCst), 10);
}

#[test]
pub fn test_int_pause() {
    let expect_cycles = {
        let mut machine = machine_build::int(
            "tests/programs/pause_resume",
            vec![],
            VERSION2,
            ISA_IMC | ISA_A | ISA_B,
        );
        machine.run().unwrap();
        machine.machine.cycles()
    };

    let mut machine = machine_build::int(
        "tests/programs/pause_resume",
        vec![],
        VERSION2,
        ISA_IMC | ISA_A | ISA_B,
    );
    let branch_pause_cnt = Arc::new(AtomicU32::new(0));
    let branch_pause_cnt_jh = branch_pause_cnt.clone();
    let signal = machine.machine.pause();
    let jh = std::thread::spawn(move || {
        loop {
            let result = machine.run();
            if result == Err(Error::Pause) {
                branch_pause_cnt_jh.fetch_add(1, Ordering::SeqCst);
                continue;
            } else {
                assert!(result.is_ok());
                assert_eq!(result.unwrap(), 0);
                assert_eq!(machine.machine.cycles(), expect_cycles);
                break;
            }
        }
    });
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        signal.interrupt()
    }
    jh.join().unwrap();
    assert_eq!(branch_pause_cnt.load(Ordering::SeqCst), 10);
}

#[cfg(has_asm)]
#[test]
pub fn test_asm_branchless_ecalls_observe_pre_run_interrupt() {
    let mut machine = machine_build::asm(
        "tests/programs/branchless_ecall_loop",
        vec![],
        VERSION2,
        ISA_IMC | ISA_A | ISA_B,
    );
    machine.inner_mut().set_max_cycles(500_000);

    let signal = machine.machine.pause();
    signal.interrupt();

    let result = machine.run();
    assert_eq!(
        result,
        Err(Error::Pause),
        "branchless ECALL trace must observe the pre-run pause signal"
    );
}
