MEMORY
{
    /* 128K, minus the last 2 pages (4K): calibration lives there (cal.rs) */
    FLASH : ORIGIN = 0x08000000, LENGTH = 124K
    /* SRAM1 + SRAM2 + CCMRAM */
    RAM   : ORIGIN = 0x20000000, LENGTH =  32K
}
