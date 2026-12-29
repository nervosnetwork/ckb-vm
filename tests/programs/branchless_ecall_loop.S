  .global _start
_start:
  li a0, 0
  li a7, 1000

  .rept 100000
  ecall
  .endr

  li a0, 0
  li a7, 93
  ecall
