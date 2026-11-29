#![cfg(has_asm)]
use ckb_vm::cost_model::constant_cycles;
use ckb_vm::decoder::InstDecoder;
use ckb_vm::error::OutOfBoundKind;
use ckb_vm::machine::asm::traces::SimpleFixedTraceDecoder;
use ckb_vm::machine::asm::{AsmCoreMachine, AsmDefaultMachineBuilder, AsmMachine};
use ckb_vm::machine::{CoreMachine, VERSION0, VERSION1, VERSION2, VERSION3};
use ckb_vm::memory::Memory;
use ckb_vm::registers::{A0, A1, A2, A3, A4, A5, A7};
use ckb_vm::{Debugger, DefaultMachineRunner, Error, ISA_IMC, Register, SupportMachine, Syscalls};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
pub mod machine_build;

#[test]
fn test_trace_successors_with_colliding_targets() {
    use ckb_vm::decoder::DefaultDecoder;
    use ckb_vm::machine::{
        AbstractDefaultMachineBuilder,
        asm::{
            AbstractAsmMachine,
            traces::{MemoizedDynamicTraceDecoder, SimpleFixedTraceDecoder, TraceDecoder},
        },
    };
    fn run<D: TraceDecoder>(v: u32, limit: u64) -> Result<i8, Error> {
        let mut core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, v, limit);
        let mut first = vec![0x13u32; 16]; // Fall through a full fixed trace.
        first.extend([0x00150513, 0x7fd0706f, 0x73]); // addi a0,a0,1; j 0x9040; ecall
        let mut second = vec![0x13; 16];
        second.extend([0x00250513, 0x00051463, 0x00100073, 0xffdf706f]); // addi a0,a0,2; bnez a0,+8; ebreak; j 0x1048
        // 0x1040 and 0x9040 compete for the same fixed trace slot.
        for (pc, code) in [(0x1000, first), (0x9000, second)] {
            let bytes = code
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>();
            core.init_pages(
                pc,
                4096,
                ckb_vm::memory::FLAG_EXECUTABLE,
                Some(bytes.into()),
                0,
            )?;
        }
        core.set_register(A7, 93);
        core.update_pc(0x1000);
        core.commit_pc();
        let core = AbstractDefaultMachineBuilder::<_, D>::new(core)
            .instruction_cycle_func(Box::new(constant_cycles))
            .build();
        AbstractAsmMachine::new(core).run()
    }
    for v in [VERSION0, VERSION1, VERSION2] {
        for limit in [21, 22, 23] {
            let expected = if limit < 22 {
                Err(Error::CyclesExceeded)
            } else {
                Ok(3)
            };
            assert_eq!(
                run::<SimpleFixedTraceDecoder<DefaultDecoder>>(v, limit),
                expected
            );
            assert_eq!(
                run::<MemoizedDynamicTraceDecoder<DefaultDecoder>>(v, limit),
                expected
            );
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn test_taken_offset_is_only_a_hint() {
    use ckb_vm::instructions::{Utype, set_instruction_length_4};
    use ckb_vm::machine::asm::{ckb_vm_asm_execute, traces::label_from_fastpath_opcode};
    use ckb_vm_definitions::asm::{FixedTrace, InvokeData, TRACE_SIZE};
    use ckb_vm_definitions::{asm::RET_DECODE_TRACE, instructions::OP_JAL};
    let mut table = vec![FixedTrace::default(); TRACE_SIZE];
    let mut core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION2, 1);
    let mut pause = 0;
    let jal = set_instruction_length_4(Utype::new_s(OP_JAL, 0, 4).0);
    for hint in [1, u32::MAX] {
        core.update_pc(0);
        core.commit_pc();
        core.set_cycles(0);
        let trace = &mut table[0];
        trace.taken_offset = hint;
        trace.length = 4;
        trace.cycles = 1;
        trace.set_thread(0, jal, label_from_fastpath_opcode(OP_JAL));
        let data = InvokeData {
            pause: &mut pause,
            fixed_traces: table.as_ptr(),
            fixed_trace_mask: TRACE_SIZE as u64 - 1,
        };
        let result = unsafe { ckb_vm_asm_execute(&mut core, &data) };
        // The real destination has no trace yet.
        assert_eq!(result, RET_DECODE_TRACE);
        assert_eq!(*core.pc(), 4);
        assert_eq!(core.cycles(), 1);
    }
}

#[test]
pub fn test_asm_simple64() {
    let buffer = fs::read("tests/programs/simple64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("simple".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

pub struct CustomSyscall {}

impl<Mac: SupportMachine> Syscalls<Mac> for CustomSyscall {
    fn initialize(&mut self, _machine: &mut Mac) -> Result<(), Error> {
        Ok(())
    }

    fn ecall(&mut self, machine: &mut Mac) -> Result<bool, Error> {
        let code = &machine.registers()[A7];
        if code.to_i32() != 1111 {
            return Ok(false);
        }
        let result = machine.registers()[A0]
            .overflowing_add(&machine.registers()[A1])
            .overflowing_add(&machine.registers()[A2])
            .overflowing_add(&machine.registers()[A3])
            .overflowing_add(&machine.registers()[A4])
            .overflowing_add(&machine.registers()[A5]);
        machine.set_register(A0, result);
        Ok(true)
    }
}

#[test]
pub fn test_asm_with_custom_syscall() {
    let buffer = fs::read("tests/programs/syscall64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .syscall(Box::new(CustomSyscall {}))
        .build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("syscall".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 39);
}

pub struct CustomDebugger {
    pub value: Arc<AtomicU8>,
}

impl<Mac: SupportMachine> Debugger<Mac> for CustomDebugger {
    fn initialize(&mut self, _machine: &mut Mac) -> Result<(), Error> {
        self.value.store(1, Ordering::Relaxed);
        Ok(())
    }

    fn ebreak(&mut self, _machine: &mut Mac) -> Result<(), Error> {
        self.value.store(2, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
pub fn test_asm_ebreak() {
    let buffer = fs::read("tests/programs/ebreak64").unwrap().into();
    let value = Arc::new(AtomicU8::new(0));

    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .debugger(Box::new(CustomDebugger {
            value: Arc::clone(&value),
        }))
        .build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("ebreak".into())].into_iter())
        .unwrap();
    assert_eq!(value.load(Ordering::Relaxed), 1);
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(value.load(Ordering::Relaxed), 2);
}

#[test]
pub fn test_asm_simple_cycles() {
    let buffer = fs::read("tests/programs/simple64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, 708);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .instruction_cycle_func(Box::new(constant_cycles))
        .build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("syscall".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);

    assert_eq!(SupportMachine::cycles(&machine.machine), 708);
}

#[test]
pub fn test_asm_simple_max_cycles_reached() {
    let buffer = fs::read("tests/programs/simple64").unwrap().into();
    // Running simple64 should consume 708 cycles using dummy cycle func
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, 700);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .instruction_cycle_func(Box::new(constant_cycles))
        .build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("syscall".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.unwrap_err(), Error::CyclesExceeded);
}

#[test]
pub fn test_asm_trace() {
    let buffer = fs::read("tests/programs/trace64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("simple".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(16)));
}

#[test]
pub fn test_asm_jump0() {
    let buffer = fs::read("tests/programs/jump0_64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("jump0_64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(0)));
}

#[test]
pub fn test_asm_write_large_address() {
    let buffer = fs::read("tests/programs/write_large_address64")
        .unwrap()
        .into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("write_large_address64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(
        result.err(),
        Some(Error::MemOutOfBound(0xffffff00, OutOfBoundKind::Memory))
    );
}

#[test]
pub fn test_misaligned_jump64() {
    let buffer = fs::read("tests/programs/misaligned_jump64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("misaligned_jump64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
}

#[test]
pub fn test_division64() {
    let buffer = fs::read("tests/programs/division64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("division64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_mulw64() {
    let buffer = fs::read("tests/programs/mulw64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("mulw64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_invalid_read64() {
    let buffer = fs::read("tests/programs/invalid_read64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("invalid_read64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(
        result.err(),
        Some(Error::MemOutOfBound(
            0xffffffffffffffff,
            OutOfBoundKind::Memory
        ))
    );
}

#[test]
pub fn test_asm_load_elf_crash_64() {
    let buffer = fs::read("tests/programs/load_elf_crash_64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("load_elf_crash_64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(16)));
}

#[test]
pub fn test_asm_wxorx_crash_64() {
    let buffer = fs::read("tests/programs/wxorx_crash_64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("wxorx_crash_64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert_eq!(
        result.err(),
        Some(Error::MemOutOfBound(
            0xffffffffffffffff,
            OutOfBoundKind::Memory
        ))
    );
}

#[test]
pub fn test_asm_alloc_many() {
    let buffer = fs::read("tests/programs/alloc_many").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("alloc_many".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_asm_chaos_seed() {
    let buffer = fs::read("tests/programs/read_memory").unwrap().into();
    let mut asm_core1 = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION1, u64::MAX);
    asm_core1.chaos_mode = 1;
    asm_core1.chaos_seed = 100;
    let core1 = AsmDefaultMachineBuilder::new(asm_core1).build();
    let mut machine1 = AsmMachine::new(core1);
    machine1
        .load_program(&buffer, [Ok("read_memory".into())].into_iter())
        .unwrap();
    let result1 = machine1.run();
    let exit1 = result1.unwrap();

    let mut asm_core2 = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION1, u64::MAX);
    asm_core2.chaos_mode = 1;
    asm_core2.chaos_seed = 100;
    let core2 = AsmDefaultMachineBuilder::new(asm_core2).build();
    let mut machine2 = AsmMachine::new(core2);
    machine2
        .load_program(&buffer, [Ok("read_memory".into())].into_iter())
        .unwrap();
    let result2 = machine2.run();
    let exit2 = result2.unwrap();

    assert_eq!(exit1, exit2);
    // Read 8 bytes from 0x300000, it is very unlikely that they are both 0.
    assert!(machine1.machine.memory_mut().load64(&0x300000).unwrap() != 0);
    assert!(machine2.machine.memory_mut().load64(&0x300000).unwrap() != 0);
}

#[test]
pub fn test_asm_rvc_pageend() {
    let buffer = fs::read("tests/programs/rvc_pageend").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("rvc_pageend".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

pub struct OutOfCyclesSyscall {}

impl<Mac: SupportMachine> Syscalls<Mac> for OutOfCyclesSyscall {
    fn initialize(&mut self, _machine: &mut Mac) -> Result<(), Error> {
        Ok(())
    }

    fn ecall(&mut self, machine: &mut Mac) -> Result<bool, Error> {
        let code = &machine.registers()[A7];
        if code.to_i32() != 1111 {
            return Ok(false);
        }
        machine.add_cycles_no_checking(100)?;
        let result = machine.registers()[A0]
            .overflowing_add(&machine.registers()[A1])
            .overflowing_add(&machine.registers()[A2])
            .overflowing_add(&machine.registers()[A3])
            .overflowing_add(&machine.registers()[A4])
            .overflowing_add(&machine.registers()[A5]);
        machine.set_register(A0, result);
        Ok(true)
    }
}

#[test]
pub fn test_asm_outofcycles_in_syscall() {
    let buffer = fs::read("tests/programs/syscall64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, 20);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .instruction_cycle_func(Box::new(constant_cycles))
        .syscall(Box::new(OutOfCyclesSyscall {}))
        .build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("syscall".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.unwrap_err(), Error::CyclesExceeded);
    assert_eq!(machine.machine.cycles(), 108);
    assert_eq!(machine.machine.registers()[A0], 39);
}

#[test]
pub fn test_asm_cycles_overflow() {
    let buffer = fs::read("tests/programs/simple64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .instruction_cycle_func(Box::new(constant_cycles))
        .build();
    let mut machine = AsmMachine::new(core);
    machine.machine.set_cycles(u64::MAX - 10);
    machine
        .load_program(&buffer, [Ok("simple64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.unwrap_err(), Error::CyclesOverflow);
}

#[test]
pub fn test_decoder_instructions_cache_pc_out_of_bound_timeout() {
    let buffer = fs::read("tests/programs/decoder_instructions_cache_pc_out_of_bound_timeout")
        .unwrap()
        .into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core)
        .instruction_cycle_func(Box::new(constant_cycles))
        .build();
    let mut machine = AsmMachine::new(core);
    machine.machine.set_cycles(u64::MAX - 10);
    machine
        .load_program(&buffer, [Ok("simple64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        Error::MemOutOfBound(0x400000, OutOfBoundKind::Memory)
    );
}

#[test]
fn test_asm_step() {
    let buffer = fs::read("tests/programs/simple64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("simple64".into())].into_iter())
        .unwrap();

    let result = || -> Result<i8, Error> {
        let mut decoder = SimpleFixedTraceDecoder::new::<u64>(ISA_IMC, VERSION0);
        machine.machine.set_running(true);
        while machine.machine.running() {
            machine.step(&mut decoder)?;
        }
        Ok(machine.machine.exit_code())
    }();

    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
fn test_asm_thread_safe() {
    let buffer = fs::read("tests/programs/mulw64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("mulw64".into())].into_iter())
        .unwrap();
    let thread_join_handle = thread::spawn(move || {
        let result = machine.run();
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 0);
    });
    thread_join_handle.join().unwrap();
}

#[test]
fn test_zero_address() {
    let buffer = fs::read("tests/programs/zero_address").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION1, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("zero".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_big_binary() {
    let buffer = fs::read("tests/programs/big_binary").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new_with_memory(
        ISA_IMC,
        VERSION2,
        u64::MAX,
        1024 * 512,
    );
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    let result = machine.load_program(&buffer, [Ok("simple".into())].into_iter());
    assert_eq!(
        result,
        Err(Error::MemOutOfBound(0x111000, OutOfBoundKind::Memory))
    );
}

#[cfg(not(feature = "enable-chaos-mode-by-default"))]
#[test]
fn test_fast_memory_initialization_bug() {
    let isa = ISA_IMC;
    let version = VERSION1;
    let buffer = fs::read("tests/programs/big_binary").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(isa, version, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    unsafe {
        let memory = machine.machine.inner_mut().memory_ptr as *mut u8;
        memory.write(0x01);
    }
    machine.load_program(&buffer, [].into_iter()).unwrap();
    assert_eq!(machine.machine.memory_mut().load8(&0).unwrap(), 0);
}

#[test]
pub fn test_memory_load_crash() {
    let buffer = fs::read("tests/programs/memory_crash").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    let result = machine.load_program(&buffer, [Ok("memory_crash".into())].into_iter());
    assert_eq!(result.unwrap_err(), Error::MemWriteOnExecutablePage(1023));
}

#[test]
pub fn test_nop64() {
    let buffer = fs::read("tests/programs/nop64").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("nop64".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_nop_loop() {
    let buffer = fs::read("tests/programs/nop_loop").unwrap().into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("nop_loop".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_aarch64_frame_marker() {
    let buffer = fs::read("tests/programs/aarch64_frame_marker")
        .unwrap()
        .into();
    let asm_core = <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION3, u64::MAX);
    let core = AsmDefaultMachineBuilder::new(asm_core).build();
    let mut machine = AsmMachine::new(core);
    machine
        .load_program(&buffer, [Ok("aarch64_frame_marker".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
    let frame_1 = unsafe { *((machine.machine.inner_mut().frames_ptr as *const u8).add(1)) };
    assert_eq!(frame_1, 1);
}
