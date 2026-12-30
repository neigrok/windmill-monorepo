/* Added to the linker's own layout. A section of this name is not loaded, and goes with the symbols where they are stripped. */
SECTIONS {
  .debug_uniffi (INFO) : { KEEP(*(.rodata.UNIFFI_META_*)) }
} INSERT AFTER .rodata;
