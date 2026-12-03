.global _start
_start:
  li a1, 0x400000
  lb a2, -2(a1)
  lb a3, -1(a1)
  li a0, 0
  li a7, 93
  ecall
