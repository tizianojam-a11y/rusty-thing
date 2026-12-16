//! rusty-thing: the start-up for a board whose flash does not work. The PC puts the internal RAM
//! part of the firmware in place through the ROM download mode, and this code receives the PSRAM
//! part over USB Serial/JTAG. Nothing here touches the flash.
//!
//! The PC side is `tools/usbboot.py`. Every value is a little-endian 32-bit word:
//!
//! ```text
//! board -> PC   READY, PSRAM size in bytes     again and again, until the PC answers
//! PC -> board   GO, number of pieces
//! PC -> board   address, length, sum, data     for each piece
//! board -> PC   TAKEN, or WRONG and it stops   after each piece
//! ```
//!
//! The pieces can also be in memory already: then who started this firmware leaves [`HANDED`] in
//! `LP_STORE12`, the address of a list in `LP_STORE13`, and in `LP_STORE14` the size of PSRAM, or zero
//! if PSRAM is still off. The list is a count, and then address, length, sum, and where the data is
//! now, for each piece. A piece that is in its place is only checked. `fw/boot` uses both cases.
//!
//! The rules of `code_in_psram` apply: only inlined code, ROM functions, and `.rwtext.checked`.

use core::sync::atomic::Ordering;

use super::{EXTMEM_ORIGIN, code_in_psram as boot, implem as chip};
use crate::{
    peripherals::{EFUSE, HP_SYS_CLKRST, LP_AON_CLKRST, LP_SYS, PMU, TIMG0, TIMG1, USB_DEVICE},
    private::panic_free::{add, load_word, stop, store_word, sub},
    soc::{CACHE_MAP_L1_DCACHE, CACHE_MAP_L1_ICACHE_0, CACHE_MAP_L1_ICACHE_1, regi2c},
};

const READY: u32 = u32::from_le_bytes(*b"RDY1");
const GO: u32 = u32::from_le_bytes(*b"GO!1");
const TAKEN: u32 = u32::from_le_bytes(*b"OK!1");
const WRONG: u32 = u32::from_le_bytes(*b"BAD1");

/// "Here is the list". A power-on clears these registers, and the ROM does not use them
/// (`esp32p4/rom/rtc.h`).
const HANDED: u32 = u32::from_le_bytes(*b"HND1");

/// `cache_size_t` and `cache_line_size_t` of ESP-IDF `esp32p4/rom/cache.h`: 256 KB, 128 bytes. The
/// linker script reserves 256 KB.
const L2_256K: u32 = 10;
const L2_LINE_128: u32 = 4;
const L2: u32 = 1 << 5;

unsafe extern "C" {
    /// Where the app programs start. They are in PSRAM too, above the memory that the firmware
    /// shares out. `fw/system/apps-usb.x` sets it.
    static _usb_boot_top: u8;
    /// Where the memory that the firmware shares out, and that DMA may use, ends. The same address
    /// in the system; `fw/boot` uses the rest of PSRAM as a desk.
    static _usb_boot_end: u8;

    fn ets_update_cpu_frequency(mhz: u32);
    fn Cache_WriteBack_All(map: u32);
    fn Cache_Invalidate_All(map: u32);
    fn Cache_Set_L2_Cache_Mode(size: u32, ways: u32, line: u32);
    fn Cache_Enable_L2_Cache(autoload: u32);
}

// The ROM jumps here with its own interrupts on. They must not reach our trap vector.
core::arch::global_asm!(
    r#"
    .section .init, "ax"
    .global _usb_boot_entry
    _usb_boot_entry:
        csrci mstatus, 8
        fence
        fence.i
        j _start
    "#
);

/// The end of the PSRAM that the firmware shares out.
pub(crate) fn top() -> usize {
    &raw const _usb_boot_end as usize
}

#[inline(always)]
fn byte_in() -> Option<u32> {
    let usb = USB_DEVICE::regs();
    if usb
        .ep1_conf()
        .read()
        .serial_out_ep_data_avail()
        .bit_is_clear()
    {
        return None;
    }
    Some(usb.ep1().read().rdwr_byte().bits() as u32)
}

#[inline(always)]
fn word_in() -> u32 {
    let mut word = 0;
    let mut n = 0;
    while n < 4 {
        if let Some(b) = byte_in() {
            word = (word >> 8) | (b << 24);
            n = add(n, 1);
        }
    }
    word
}

/// Sends two words. Gives up if the PC does not read: it has to answer anyway.
#[inline(always)]
fn say(a: u32, b: u32) {
    let usb = USB_DEVICE::regs();
    let mut patience = 0;
    while usb
        .ep1_conf()
        .read()
        .serial_in_ep_data_free()
        .bit_is_clear()
    {
        patience = add(patience, 1);
        if patience > 100_000 {
            return;
        }
    }
    let mut n = 0;
    while n < 8 {
        let word = if n < 4 { a } else { b };
        let byte = (word >> ((n & 3) * 8)) as u8;
        usb.ep1().write(|w| unsafe { w.rdwr_byte().bits(byte) });
        n = add(n, 1);
    }
    usb.ep1_conf().modify(|_, w| w.wr_done().set_bit());
}

/// Ends the flash boot protection of both main watchdogs, as `bootloader_config_wdt` of ESP-IDF does.
/// `Wdt::disable` leaves this bit alone, and the watchdog resets the chip about two seconds later.
#[inline(always)]
fn stop_rom_watchdog() {
    // The write key of `WDTWPROTECT`: `timer/timg.rs`, `set_write_protection`.
    const KEY: u32 = 0x50D8_3AA1;
    for timer in [TIMG0::ptr(), TIMG1::ptr()] {
        // SAFETY: nobody else runs yet.
        let timer = unsafe { &*timer };
        timer
            .wdtwprotect()
            .write(|w| unsafe { w.wdt_wkey().bits(KEY) });
        timer
            .wdtconfig0()
            .modify(|_, w| w.wdt_flashboot_mod_en().clear_bit());
        timer
            .wdtconfig0()
            .modify(|_, w| w.wdt_conf_update_en().set_bit());
        timer
            .wdtwprotect()
            .write(|w| unsafe { w.wdt_wkey().bits(0) });
    }
}

/// Sets the core voltage, as the second stage bootloader does. The rest of the HAL counts on it: see
/// the note on the active regulator in `rtc_cntl/rtc/esp32p4.rs`. Without it the CPU stops when the
/// clock goes up to 400 MHz.
///
/// ESP-IDF `bootloader_hardware_init`, `rtc_clk_init` and `get_act_hp_dbias` (chip v3.2).
#[inline(always)]
fn set_voltage() {
    regi2c::I2C_BIAS_DREG_1P1.write_field(10);
    regi2c::I2C_BIAS_DREG_1P1_PVT.write_field(10);
    regi2c::I2C_DIG_REG_FORCE_RTC_DREG.write_field(1);
    regi2c::I2C_DIG_REG_FORCE_DIG_DREG.write_field(1);
    regi2c::I2C_DIG_REG_XPD_RTC_REG.write_field(0);
    regi2c::I2C_DIG_REG_XPD_DIG_REG.write_field(0);
    // CK, REF_OUT_BUF, IPH and VGATE_BUF.
    regi2c::I2C_BIAS_OR_FORCE_XPD.write_field(0);

    // The calibration of this chip. Straight from the registers: the eFuse functions are in PSRAM.
    // `BLK_VERSION` is bits 8..13 of word 2, `ACTIVE_HP_DBIAS` and `ACTIVE_LP_DBIAS` are bits
    // 16..20 and 20..24 of word 4 (`efuse_reg.h`). The block is valid from version 0.2 on.
    let efuse = EFUSE::regs();
    let version = efuse.rd_mac_sys2().read().bits() >> 8;
    let calibrated = version & 0x18 != 0 || version & 7 >= 2;
    let word = efuse.rd_mac_sys4().read().bits();
    let pick = |value: u32, offset: u32, default: u32| {
        if calibrated && value != 0 {
            let value = value.wrapping_add(offset);
            if value > 31 { 31 } else { value }
        } else {
            default
        }
    };
    let hp = pick(word >> 16 & 15, 16, 24) as u8;
    let lp = pick(word >> 20 & 15, 20, 29) as u8;

    let pmu = PMU::regs();
    unsafe {
        pmu.hp_active_hp_regulator0().modify(|_, w| {
            w.hp_active_hp_regulator_xpd().set_bit();
            w.hp_active_hp_regulator_dbias().bits(hp)
        });
        pmu.hp_sleep_lp_regulator0()
            .modify(|_, w| w.hp_sleep_lp_regulator_dbias().bits(lp));
        let measured = pmu.hp_active_hp_regulator0().read().hp_dbias_vol().bits();
        let vset = if measured > 27 { measured } else { 27 };

        // To the external DC/DC converter, with the order that chips from v3.2 on need.
        pmu.dcm_ctrl()
            .modify(|_, w| w.dcdc_fb_res_force_pd().set_bit());
        pmu.dcm_ctrl().modify(|_, w| w.dcdc_done_force().clear_bit());
        pmu.dcm_ctrl().modify(|_, w| w.dcdc_on_req().set_bit());
        pmu.power_dcdc_switch().modify(|_, w| {
            w.force_dcdc_switch_pu().clear_bit();
            w.force_dcdc_switch_pd().clear_bit()
        });
        pmu.hp_active_bias()
            .modify(|_, w| w.hp_active_dcm_vset().bits(vset));
        crate::rom::ets_delay_us(1000);
        LP_SYS::regs()
            .sys_ctrl()
            .modify(|_, w| w.lp_fib_sel().bits(0xEF));
        pmu.dcm_ctrl()
            .modify(|_, w| w.dcdc_fb_res_force_pd().clear_bit());
        crate::rom::ets_delay_us(10);
        pmu.hp_active_hp_regulator0()
            .modify(|_, w| w.hp_active_hp_regulator_xpd().clear_bit());
    }
}

/// Runs the CPU and the buses at 100 MHz, as the second stage bootloader does. The ROM leaves the
/// CPU on the 40 MHz crystal, and PSRAM at 250 MHz then loses writes (see `low_speed`). Seen on the
/// board: the first write back from the L2 cache never ended.
///
/// The steps and their order are those of ESP-IDF `rtc_clk_cpll_configure` and
/// `rtc_clk_cpu_freq_to_cpll_mhz`. `clock::init` later does the same again for the full speed.
#[inline(always)]
fn raise_clock() {
    let clocks = HP_SYS_CLKRST::regs();
    let root = LP_AON_CLKRST::regs().lp_aonclkrst_hp_clk_ctrl();
    // Who started us may have left the CPU on this PLL: 0 is the crystal. Then the PLL is powered, as
    // `clk_ll_cpll_enable` does: bits 17, 23 and 27 are `PMU_TIE_HIGH_GLOBAL_CPLL_ICG`,
    // `PMU_TIE_HIGH_XPD_CPLL_I2C` and `PMU_TIE_HIGH_XPD_CPLL` in `pmu_reg.h`.
    unsafe {
        root.modify(|_, w| w.lp_aonclkrst_hp_root_clk_src_sel().bits(0));
        PMU::regs()
            .imm_hp_ck_power()
            .modify(|r, w| w.bits(r.bits() | 1 << 17 | 1 << 23 | 1 << 27));
    }
    clocks
        .ana_pll_ctrl0()
        .modify(|_, w| w.cpu_pll_cal_stop().clear_bit());
    // 400 MHz: the values of `configure_cpll_clk_impl`.
    regi2c::I2C_CPLL_OC_REF_DIV.write_reg(0x50);
    regi2c::I2C_CPLL_OC_DIV_7_0.write_reg(10);
    regi2c::I2C_CPLL_OC_DCUR.write_reg(0x73);
    while clocks
        .ana_pll_ctrl0()
        .read()
        .cpu_pll_cal_end()
        .bit_is_clear()
    {}
    crate::rom::ets_delay_us(10);
    clocks
        .ana_pll_ctrl0()
        .modify(|_, w| w.cpu_pll_cal_stop().set_bit());

    // CPU = root / 4, and the memory, system and peripheral buses as fast as the CPU.
    unsafe {
        clocks
            .root_clk_ctrl2()
            .modify(|_, w| w.apb_clk_div_num().bits(0));
        update();
        clocks
            .root_clk_ctrl1()
            .modify(|_, w| w.sys_clk_div_num().bits(0).mem_clk_div_num().bits(0));
        update();
        clocks
            .root_clk_ctrl0()
            .modify(|_, w| w.cpu_clk_div_num().bits(3));
        update();
        // 1: the CPLL.
        root.modify(|_, w| w.lp_aonclkrst_hp_root_clk_src_sel().bits(1));
        ets_update_cpu_frequency(100);
    }
}

#[inline(always)]
fn update() {
    let reg = HP_SYS_CLKRST::regs().root_clk_ctrl0();
    reg.modify(|_, w| w.soc_clk_div_update().set_bit());
    while reg.read().soc_clk_div_update().bit_is_set() {}
}

/// Starts PSRAM and receives what goes there.
#[unsafe(link_section = ".init")]
#[inline(never)]
pub(crate) fn start() {
    chip::park_other_core();
    // SAFETY: one core runs. The ROM wrote the firmware through the data cache, and the firmware
    // also uses the uncached alias: first everything goes to memory. Then the L2 cache starts, as
    // ESP-IDF `cache_hal_init` does; it takes the 256 KB that the linker script keeps free.
    unsafe {
        Cache_WriteBack_All(CACHE_MAP_L1_DCACHE);
        Cache_Invalidate_All(CACHE_MAP_L1_ICACHE_0 | CACHE_MAP_L1_ICACHE_1);
    }
    let mail = LP_SYS::regs();
    let handed = mail.lp_store12().read().bits() == HANDED;
    let list = mail.lp_store13().read().bits();
    let mut size = mail.lp_store14().read().bits() as usize;
    // It counts once: a reset must not find it.
    mail.lp_store12().write(|w| unsafe { w.bits(0) });
    if !handed || size == 0 {
        unsafe {
            Cache_Set_L2_Cache_Mode(L2_256K, 8, L2_LINE_128);
            Cache_Invalidate_All(L2);
            Cache_Enable_L2_Cache(0);
        }
        stop_rom_watchdog();
        set_voltage();
        raise_clock();
        size = chip::start_psram();
    }
    boot::SIZE.store(size, Ordering::Relaxed);

    let start = EXTMEM_ORIGIN as u32;
    let end = add(start, size as u32);
    if handed {
        take_list(list, start, end);
        return;
    }

    // The PC may open the port late, and what it sent before that can be in the way.
    let mut last = 0;
    let mut wait = 0u32;
    while last != GO {
        if let Some(b) = byte_in() {
            last = (last >> 8) | (b << 24);
        } else {
            if wait & 0xF_FFFF == 0 {
                say(READY, size as u32);
            }
            wait = add(wait, 1);
        }
    }

    let top = &raw const _usb_boot_top as u32;
    let mut code_end = start;
    let mut left = word_in();
    while left != 0 {
        let to = word_in();
        let len = word_in();
        let want = word_in();
        if (to | len) & 3 != 0 || to < start || to >= end || len > sub(end, to) {
            say(WRONG, to);
            stop();
        }
        let mut at = to;
        let stop_at = add(to, len);
        while at < stop_at {
            unsafe { store_word(at as *mut u32, word_in()) };
            at = add(at, 4);
        }
        // From the cache to PSRAM, then the sum of what PSRAM gives back.
        chip::cache_writeback(to, len);
        let sum = sum_of(to, len);
        if sum != want {
            say(WRONG, sum);
            stop();
        }
        if to < top && stop_at > code_end {
            code_end = stop_at;
        }
        say(TAKEN, sum);
        left = sub(left, 1);
    }
    boot::finish(start, code_end, end);
}

/// The sum of what PSRAM, not the cache, holds.
#[inline(always)]
fn sum_of(from: u32, len: u32) -> u32 {
    chip::cache_invalidate(from, len);
    let (mut at, stop_at) = (from, add(from, len));
    let mut sum = 0u32;
    while at < stop_at {
        sum = sum.rotate_left(1) ^ unsafe { load_word(at as *const u32) };
        at = add(at, 4);
    }
    sum
}

/// Puts the pieces of the list in place. Stops on a wrong one: who made the list checked it.
#[inline(always)]
fn take_list(list: u32, start: u32, end: u32) {
    let top = &raw const _usb_boot_top as u32;
    let mut code_end = start;
    let mut left = unsafe { load_word(list as *const u32) };
    let mut entry = add(list, 4);
    while left != 0 {
        let word = |i: u32| unsafe { load_word(add(entry, i) as *const u32) };
        let (to, len, want, from) = (word(0), word(4), word(8), word(12));
        if (to | len | from) & 3 != 0 || to < start || to >= end || len > sub(end, to) {
            say(WRONG, to);
            stop();
        }
        let stop_at = add(to, len);
        if from != to {
            let (mut at, mut source) = (to, from);
            while at < stop_at {
                unsafe { store_word(at as *mut u32, load_word(source as *const u32)) };
                at = add(at, 4);
                source = add(source, 4);
            }
            chip::cache_writeback(to, len);
        }
        let sum = sum_of(to, len);
        if sum != want {
            say(WRONG, sum);
            stop();
        }
        if to < top && stop_at > code_end {
            code_end = stop_at;
        }
        entry = add(entry, 16);
        left = sub(left, 1);
    }
    boot::finish(start, code_end, end);
}
