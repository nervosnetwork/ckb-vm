use ckb_vm::cost_model::constant_cycles;
use ckb_vm::error::OutOfBoundKind;
use ckb_vm::machine::{VERSION0, VERSION1, VERSION2, ValidationMode};
use ckb_vm::registers::{A0, A1, A2, A3, A4, A5, A7};
use ckb_vm::{
    CoreMachine, DEFAULT_MEMORY_SIZE, Debugger, DefaultCoreMachine, DefaultMachineRunner, Error,
    FlatMemory, ISA_B, ISA_IMC, Memory, RISCV_PAGESIZE, Register, RustDefaultMachineBuilder,
    SparseMemory, SupportMachine, Syscalls, WXorXMemory, rng, run,
};
#[cfg(has_asm)]
use ckb_vm_definitions::asm::AsmCoreMachine;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
pub mod machine_build;

#[test]
pub fn test_andi() {
    let buffer = fs::read("tests/programs/andi").unwrap().into();
    let result = run::<u32, SparseMemory<u32>>(&buffer, &vec!["andi".into()]);
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_nop() {
    let buffer = fs::read("tests/programs/nop").unwrap().into();
    let result = run::<u32, SparseMemory<u32>>(&buffer, &vec!["nop".into()]);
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
pub fn test_custom_syscall() {
    let buffer = fs::read("tests/programs/syscall64").unwrap().into();
    let core_machine =
        DefaultCoreMachine::<u64, SparseMemory<u64>>::new(ISA_IMC, VERSION0, u64::MAX);
    let mut machine = RustDefaultMachineBuilder::new(core_machine)
        .syscall(Box::new(CustomSyscall {}))
        .build();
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
pub fn test_ebreak() {
    let buffer = fs::read("tests/programs/ebreak64").unwrap().into();
    let value = Arc::new(AtomicU8::new(0));
    let core_machine =
        DefaultCoreMachine::<u64, SparseMemory<u64>>::new(ISA_IMC, VERSION0, u64::MAX);
    let mut machine = RustDefaultMachineBuilder::new(core_machine)
        .debugger(Box::new(CustomDebugger {
            value: Arc::clone(&value),
        }))
        .build();
    machine
        .load_program(&buffer, [Ok("ebreak".into())].into_iter())
        .unwrap();
    assert_eq!(value.load(Ordering::Relaxed), 1);
    let result = machine.run();
    assert!(result.is_ok());
    assert_eq!(value.load(Ordering::Relaxed), 2);
}

#[test]
pub fn test_trace() {
    let buffer = fs::read("tests/programs/trace64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["trace64".into()]);
    assert!(result.is_err());
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(16)));
}

#[test]
pub fn test_jump0() {
    let buffer = fs::read("tests/programs/jump0_64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["jump0_64".into()]);
    assert!(result.is_err());
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(0)));
}

#[test]
pub fn test_misaligned_jump64() {
    let buffer = fs::read("tests/programs/misaligned_jump64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["misaligned_jump64".into()]);
    assert!(result.is_ok());
}

#[test]
pub fn test_division64() {
    let buffer = fs::read("tests/programs/division64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["division64".into()]);
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), 0);
}

#[test]
pub fn test_mulw64() {
    let buffer = fs::read("tests/programs/mulw64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["mulw64".into()]);
    assert!(result.is_ok());
}

#[test]
pub fn test_invalid_file_offset64() {
    let buffer = fs::read("tests/programs/invalid_file_offset64")
        .unwrap()
        .into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["invalid_file_offset64".into()]);
    assert_eq!(
        result.err(),
        Some(Error::ElfSegmentAddrOrSizeError(0x10000))
    );
}

#[test]
pub fn test_strict_rejects_overlapping_load_segments() {
    let buffer = fs::read("tests/programs/audit_overlap_root")
        .unwrap()
        .into();
    let core_machine =
        DefaultCoreMachine::<u64, SparseMemory<u64>>::new(ISA_IMC, VERSION2, u64::MAX);
    let mut machine = RustDefaultMachineBuilder::new(core_machine)
        .validation_mode(ValidationMode::Strict)
        .build();
    assert_eq!(
        machine.load_elf(&buffer, true),
        Err(Error::ElfOverlappingLoadingActions)
    );
}

#[test]
#[cfg_attr(all(miri, feature = "miri-ci"), ignore)]
pub fn test_op_rvc_srli_crash_32() {
    let buffer = fs::read("tests/programs/op_rvc_srli_crash_32")
        .unwrap()
        .into();
    let result = run::<u32, SparseMemory<u32>>(&buffer, &vec!["op_rvc_srli_crash_32".into()]);
    assert!(matches!(
        result.err(),
        Some(Error::InvalidInstruction { .. })
    ));
}

#[test]
pub fn test_op_rvc_srai_crash_32() {
    let buffer = fs::read("tests/programs/op_rvc_srai_crash_32")
        .unwrap()
        .into();
    let result = run::<u32, SparseMemory<u32>>(&buffer, &vec!["op_rvc_srai_crash_32".into()]);
    assert!(matches!(
        result.err(),
        Some(Error::InvalidInstruction { .. })
    ));
}

#[test]
pub fn test_op_rvc_slli_crash_32() {
    let buffer = fs::read("tests/programs/op_rvc_slli_crash_32")
        .unwrap()
        .into();
    let result = run::<u32, SparseMemory<u32>>(&buffer, &vec!["op_rvc_slli_crash_32".into()]);
    assert!(matches!(
        result.err(),
        Some(Error::InvalidInstruction { .. })
    ));
}

#[test]
pub fn test_load_elf_crash_64() {
    let buffer = fs::read("tests/programs/load_elf_crash_64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["load_elf_crash_64".into()]);
    assert_eq!(result.err(), Some(Error::MemWriteOnExecutablePage(16)));
}

#[test]
pub fn test_wxorx_crash_64() {
    let buffer = fs::read("tests/programs/wxorx_crash_64").unwrap().into();
    let result = run::<u64, SparseMemory<u64>>(&buffer, &vec!["wxorx_crash_64".into()]);
    assert_eq!(
        result.err(),
        Some(Error::MemOutOfBound(
            0xffffffffffffffff,
            OutOfBoundKind::Memory
        ))
    );
}

#[test]
pub fn test_flat_crash_64() {
    let buffer = fs::read("tests/programs/flat_crash_64").unwrap().into();
    let core_machine = DefaultCoreMachine::<u64, FlatMemory<u64>>::new(ISA_IMC, VERSION0, u64::MAX);
    let mut machine = RustDefaultMachineBuilder::new(core_machine).build();
    let result = machine.load_program(&buffer, [Ok("flat_crash_64".into())].into_iter());
    assert_eq!(
        result.err(),
        Some(Error::MemOutOfBound(0x1100000000, OutOfBoundKind::Memory))
    );
}

#[test]
pub fn test_memory_store_empty_bytes() {
    assert_memory_store_empty_bytes(&mut FlatMemory::<u64>::new(DEFAULT_MEMORY_SIZE));
    assert_memory_store_empty_bytes(&mut SparseMemory::<u64>::new(DEFAULT_MEMORY_SIZE));
    assert_memory_store_empty_bytes(&mut WXorXMemory::<FlatMemory<u64>>::new(
        DEFAULT_MEMORY_SIZE,
    ));
    #[cfg(has_asm)]
    assert_memory_store_empty_bytes(&mut <AsmCoreMachine as SupportMachine>::new(
        ISA_IMC, VERSION0, 200_000,
    ));
}

fn assert_memory_store_empty_bytes<M: Memory>(memory: &mut M) {
    assert!(memory.store_byte(0, 0, 42).is_ok());
    assert!(memory.store_bytes(0, &[]).is_ok());
}

#[test]
pub fn test_memory_load_bytes() {
    let mut rng = rng::Rand::new(0x12345678);

    assert_memory_load_bytes_all(&mut rng, DEFAULT_MEMORY_SIZE, 1024 * 5, 0);
    assert_memory_load_bytes_all(&mut rng, DEFAULT_MEMORY_SIZE, 1024 * 5, 2);
    assert_memory_load_bytes_all(&mut rng, DEFAULT_MEMORY_SIZE, 1024 * 5, 1024 * 6);
    assert_memory_load_bytes_all(&mut rng, DEFAULT_MEMORY_SIZE, 0, 0);
}

fn assert_memory_load_bytes_all(
    rng: &mut rng::Rand,
    max_memory: usize,
    buf_size: usize,
    addr: u64,
) {
    assert_memory_load_bytes(
        rng,
        &mut SparseMemory::<u64>::new(max_memory),
        buf_size,
        addr,
    );
    assert_memory_load_bytes(rng, &mut FlatMemory::<u64>::new(max_memory), buf_size, addr);
    assert_memory_load_bytes(
        rng,
        &mut WXorXMemory::<FlatMemory<u64>>::new(max_memory),
        buf_size,
        addr,
    );

    #[cfg(has_asm)]
    assert_memory_load_bytes(
        rng,
        &mut <AsmCoreMachine as SupportMachine>::new(ISA_IMC, VERSION0, 200_000),
        buf_size,
        addr,
    );
}

fn assert_memory_load_bytes<M: Memory>(
    rng: &mut rng::Rand,
    memory: &mut M,
    buffer_size: usize,
    addr: u64,
) {
    let mut buffer_store = Vec::<u8>::new();
    buffer_store.resize(buffer_size, 0);
    rng.fill(buffer_store.as_mut_slice());

    memory
        .store_bytes(addr, &buffer_store.as_slice())
        .expect("store bytes failed");

    let buffer_load = memory
        .load_bytes(addr, buffer_store.len() as u64)
        .expect("load bytes failed")
        .to_vec();

    assert!(buffer_load.cmp(&buffer_store).is_eq());

    // length out of bound
    let outofbound_size = if buffer_store.is_empty() {
        memory.memory_size() + 1
    } else {
        buffer_store.len() + memory.memory_size()
    };
    let ret = memory.load_bytes(addr, outofbound_size as u64);
    assert!(ret.is_err());
    // TODO: For randomized tests, the exact address violating memory out of bound
    // error, is hard to derive(and will also heavily depend on implementation logic),
    // do we really need to assert the exact value causing out-of-bound error here?
    assert!(match ret.unwrap_err() {
        Error::MemOutOfBound(_, kind) => kind == OutOfBoundKind::Memory,
        _ => false,
    });

    // address out of bound
    let ret = memory.load_bytes(
        addr + memory.memory_size() as u64 + 1,
        buffer_store.len() as u64,
    );
    if buffer_store.is_empty() {
        assert!(ret.is_ok())
    } else {
        assert!(ret.is_err());
        assert!(match ret.unwrap_err() {
            Error::MemOutOfBound(_, kind) => kind == OutOfBoundKind::Memory,
            _ => false,
        });
    }

    // addr + size is overflow
    let ret = memory.load_bytes(addr + (0xFFFFFFFFFFFFFF - addr), buffer_store.len() as u64);
    if buffer_store.is_empty() {
        assert!(ret.is_ok());
    } else {
        assert!(ret.is_err());
        assert!(match ret.unwrap_err() {
            Error::MemOutOfBound(_, kind) => kind == OutOfBoundKind::Memory,
            _ => false,
        });
    }
}

pub fn test_contains_ckbforks_section() {
    let buffer = fs::read("tests/programs/ckbforks").unwrap();
    let ckbforks_exists_v0 = || -> bool {
        let elf = goblin_v023::elf::Elf::parse(&buffer).unwrap();
        for section_header in &elf.section_headers {
            if let Some(Ok(r)) = elf.shdr_strtab.get(section_header.sh_name) {
                if r == ".ckb.forks" {
                    return true;
                }
            }
        }
        return false;
    }();
    let ckbforks_exists_v1 = || -> bool {
        let elf = goblin_v040::elf::Elf::parse(&buffer).unwrap();
        for section_header in &elf.section_headers {
            if let Some(Ok(r)) = elf.shdr_strtab.get(section_header.sh_name) {
                if r == ".ckb.forks" {
                    return true;
                }
            }
        }
        return false;
    }();
    assert_eq!(ckbforks_exists_v0, true);
    assert_eq!(ckbforks_exists_v1, true);
}

#[test]
pub fn test_rvc_pageend() {
    // The last instruction of a executable memory page is an RVC instruction.
    let buffer = fs::read("tests/programs/rvc_pageend").unwrap().into();
    let core_machine =
        DefaultCoreMachine::<u64, SparseMemory<u64>>::new(ISA_IMC, VERSION0, u64::MAX);
    let mut machine = RustDefaultMachineBuilder::new(core_machine).build();
    machine
        .load_program(&buffer, [Ok("rvc_end".into())].into_iter())
        .unwrap();

    let anchor_pc: u64 = 69630;
    // Ensure that anchor_pc is in the end of the page
    assert_eq!(anchor_pc as usize % RISCV_PAGESIZE, RISCV_PAGESIZE - 2);
    let memory = machine.memory_mut();
    // Ensure that the data segment is located at anchor_pc + 2
    let data0 = memory.load16(&(anchor_pc + 2)).unwrap().to_u32();
    assert_eq!(data0, 4);
    let data1 = memory.load16(&(anchor_pc + 6)).unwrap().to_u32();
    assert_eq!(data1, 2);
    // Ensure that the anchor instruction is "c.jr a0"
    let anchor_inst = memory.load16(&anchor_pc).unwrap().to_u16();
    assert_eq!(anchor_inst, 0x8502);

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
pub fn test_outofcycles_in_syscall() {
    let buffer = fs::read("tests/programs/syscall64").unwrap().into();
    let core_machine = DefaultCoreMachine::<u64, SparseMemory<u64>>::new(ISA_IMC, VERSION0, 20);
    let mut machine = RustDefaultMachineBuilder::new(core_machine)
        .instruction_cycle_func(Box::new(constant_cycles))
        .syscall(Box::new(OutOfCyclesSyscall {}))
        .build();
    machine
        .load_program(&buffer, [Ok("syscall".into())].into_iter())
        .unwrap();
    let result = machine.run();
    assert!(result.is_err());
    assert_eq!(result.unwrap_err(), Error::CyclesExceeded);
    assert_eq!(machine.cycles(), 108);
    assert_eq!(machine.registers()[A0], 39);
}

#[test]
pub fn test_clang() {
    {
        let mut machine = machine_build::int(
            "tests/programs/clang_sample",
            vec![],
            VERSION1,
            ISA_IMC | ISA_B,
        );
        let ret = machine.run();
        assert!(ret.is_ok());
    }

    #[cfg(has_asm)]
    {
        let mut machine_asm = machine_build::asm(
            "tests/programs/clang_sample",
            vec![],
            VERSION1,
            ISA_IMC | ISA_B,
        );
        let ret_asm = machine_asm.run();
        assert!(ret_asm.is_ok());
    }

    {
        let mut machine = machine_build::int(
            "tests/programs/clang_sample",
            vec![],
            VERSION2,
            ISA_IMC | ISA_B,
        );
        let ret = machine.run();
        assert!(ret.is_ok());
    }

    #[cfg(has_asm)]
    {
        let mut machine_asm = machine_build::asm(
            "tests/programs/clang_sample",
            vec![],
            VERSION2,
            ISA_IMC | ISA_B,
        );
        let ret_asm = machine_asm.run();
        assert!(ret_asm.is_ok());
    }
}
