use crate::{RISCV_GENERAL_REGISTER_NUMBER, instructions::Instruction};
use std::alloc::{Layout, dealloc};

// The number of trace items to keep
pub const TRACE_SIZE: usize = 8192;
pub const TRACE_ITEM_LENGTH: usize = 16;

pub const RET_DECODE_TRACE: u8 = 1;
pub const RET_ECALL: u8 = 2;
pub const RET_EBREAK: u8 = 3;
pub const RET_DYNAMIC_JUMP: u8 = 4;
pub const RET_MAX_CYCLES_EXCEEDED: u8 = 5;
pub const RET_CYCLES_OVERFLOW: u8 = 6;
pub const RET_OUT_OF_BOUND: u8 = 7;
pub const RET_INVALID_PERMISSION: u8 = 8;
pub const RET_PAUSE: u8 = 9;

#[inline(always)]
pub fn calculate_slot(addr: u64) -> usize {
    (addr as usize >> 2) & (TRACE_SIZE - 1)
}

/// Byte offset into the standard fixed trace table; zero is a valid slot.
#[derive(Clone, Copy, Debug, Default)]
#[repr(transparent)]
pub struct TraceOffset(u32);

impl TraceOffset {
    pub fn for_pc(pc: u64) -> Self {
        const { assert!(TRACE_SIZE * size_of::<FixedTrace>() <= i32::MAX as usize) };
        Self((calculate_slot(pc) * size_of::<FixedTrace>()) as u32)
    }

    pub fn bytes(self) -> u32 {
        self.0
    }
}

#[repr(C)]
#[derive(Clone, Debug)]
pub struct FixedTrace {
    pub address: u64,
    pub length: u32,
    // The static branch target hint fits in the padding before cycles.
    pub taken_offset: TraceOffset,
    pub cycles: u64,
    // We are using direct threaded code here:
    // https://en.wikipedia.org/wiki/Threaded_code
    // each individual thread is made of 2 consecutive
    // items here: the jumping offset, and the actual decoded
    // instructions. Since we will use both of them as plain
    // u64 values anyway in the assembly code, we cast the
    // Instruction type to u64. A test case will ensure that
    // Instruction type stays the same as u64 type.
    pub _threads: [u64; 2 * (TRACE_ITEM_LENGTH + 1)],
}

impl FixedTrace {
    pub fn thread(&self, idx: usize) -> Option<(Instruction, u64)> {
        if idx < TRACE_ITEM_LENGTH + 1 {
            Some((self._threads[idx * 2 + 1], self._threads[idx * 2]))
        } else {
            None
        }
    }

    pub fn set_thread(&mut self, idx: usize, instruction: Instruction, thread: u64) {
        if idx < TRACE_ITEM_LENGTH + 1 {
            self._threads[idx * 2] = thread;
            self._threads[idx * 2 + 1] = instruction;
        }
    }
}

impl Default for FixedTrace {
    fn default() -> Self {
        FixedTrace {
            address: 0,
            length: 0,
            taken_offset: TraceOffset::default(),
            cycles: 0,
            _threads: [0; 2 * (TRACE_ITEM_LENGTH + 1)],
        }
    }
}

#[repr(C)]
pub struct InvokeData {
    pub pause: *mut u8,
    pub fixed_traces: *const FixedTrace,
    pub fixed_trace_mask: u64,
}

#[repr(C)]
pub struct AsmCoreMachine {
    pub registers: [u64; RISCV_GENERAL_REGISTER_NUMBER],
    pub pc: u64,
    pub next_pc: u64,
    pub running: u8,
    pub cycles: u64,
    pub max_cycles: u64,
    pub chaos_mode: u8,
    pub chaos_seed: u32,
    pub reset_signal: u8,
    pub isa: u8,
    pub version: u32,

    pub error_arg0: u64,

    pub memory_size: u64,
    pub frames_size: u64,
    pub flags_size: u64,

    pub last_read_frame: u64,
    pub last_write_page: u64,

    pub memory_ptr: u64,
    pub flags_ptr: u64,
    pub frames_ptr: u64,
}

impl Drop for AsmCoreMachine {
    fn drop(&mut self) {
        let memory_layout = Layout::from_size_align(self.memory_size as usize, 8).unwrap();
        unsafe { dealloc(self.memory_ptr as *mut u8, memory_layout) };
        let flags_layout = Layout::from_size_align(self.flags_size as usize, 8).unwrap();
        unsafe { dealloc(self.flags_ptr as *mut u8, flags_layout) };
        let frames_layout = Layout::from_size_align(self.frames_size as usize, 8).unwrap();
        unsafe { dealloc(self.frames_ptr as *mut u8, frames_layout) };
    }
}

impl AsmCoreMachine {
    pub fn set_max_cycles(&mut self, cycles: u64) {
        self.max_cycles = cycles;
    }
}

impl AsRef<AsmCoreMachine> for AsmCoreMachine {
    #[inline(always)]
    fn as_ref(&self) -> &AsmCoreMachine {
        self
    }
}

impl AsMut<AsmCoreMachine> for AsmCoreMachine {
    #[inline(always)]
    fn as_mut(&mut self) -> &mut AsmCoreMachine {
        self
    }
}
