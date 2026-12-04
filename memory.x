MEMORY
{
    /* 128K, minus the last 2K page: calibration lives there */
    FLASH : ORIGIN = 0x08000000, LENGTH = 126K
    /* SRAM1 + SRAM2 + CCMRAM */
    RAM   : ORIGIN = 0x20000000, LENGTH =  32K
}
