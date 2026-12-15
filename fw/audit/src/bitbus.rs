//! Bus pilotati a mano sui GPIO, quanto basta per chiedere «chi sei?»: comandi SD/SDIO su una
//! linea e MDIO dell'Ethernet. Lenti ma senza driver: se un componente risponde, c'è.

use esp_hal::{
    delay::Delay,
    gpio::{Flex, InputConfig, OutputConfig, Pin, Pull},
};

fn open_pin<'d>(pin: impl Pin + 'd) -> Flex<'d> {
    let mut p = Flex::new(pin);
    p.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
    p.apply_output_config(&OutputConfig::default());
    p.set_input_enable(true);
    p.set_high();
    p
}

/// Linee CLK e CMD di un bus SD/SDIO.
pub struct SdBus<'d> {
    clk: Flex<'d>,
    cmd: Flex<'d>,
    delay: Delay,
}

impl<'d> SdBus<'d> {
    pub fn new(clk: impl Pin + 'd, cmd: impl Pin + 'd) -> Self {
        let mut clk = open_pin(clk);
        clk.set_low();
        clk.set_output_enable(true);
        let mut s = Self { clk, cmd: open_pin(cmd), delay: Delay::new() };
        s.idle(100);
        s
    }

    fn tick(&mut self) -> bool {
        self.clk.set_low();
        self.delay.delay_micros(2);
        self.clk.set_high();
        let v = self.cmd.is_high();
        self.delay.delay_micros(2);
        v
    }

    /// Cicli di clock con CMD a riposo.
    pub fn idle(&mut self, n: u32) {
        self.cmd.set_output_enable(false);
        for _ in 0..n {
            self.tick();
        }
    }

    /// Manda un comando e legge una risposta di `N` byte (6 per quelle corte, 17 per R2).
    /// `None` se nessuno risponde entro 200 cicli.
    pub fn cmd<const N: usize>(&mut self, index: u8, arg: u32) -> Option<[u8; N]> {
        let a = arg.to_be_bytes();
        let mut f = [0x40 | index, a[0], a[1], a[2], a[3], 0];
        f[5] = (crc7(&f[..5]) << 1) | 1;
        self.cmd.set_high();
        self.cmd.set_output_enable(true);
        for byte in f {
            for b in (0..8).rev() {
                self.clk.set_low();
                self.cmd.set_level(((byte >> b) & 1 == 1).into());
                self.delay.delay_micros(2);
                self.clk.set_high();
                self.delay.delay_micros(2);
            }
        }
        self.cmd.set_output_enable(false);
        let mut found = false;
        for _ in 0..200 {
            if !self.tick() {
                found = true;
                break;
            }
        }
        if !found {
            return None;
        }
        let mut r = [0u8; N];
        for i in 1..N * 8 {
            r[i / 8] |= (self.tick() as u8) << (7 - i % 8);
        }
        self.idle(8);
        Some(r)
    }
}

/// CRC7 dei comandi SD (polinomio x^7 + x^3 + 1).
pub fn crc7(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &d in data {
        for b in (0..8).rev() {
            let inv = ((d >> b) & 1) ^ ((crc >> 6) & 1);
            crc = (crc << 1) & 0x7F;
            if inv == 1 {
                crc ^= 0x09;
            }
        }
    }
    crc
}

/// Argomento a 32 bit di una risposta corta.
pub fn arg_of(r: &[u8; 6]) -> u32 {
    u32::from_be_bytes([r[1], r[2], r[3], r[4]])
}

/// Bus MDIO (IEEE 802.3, clausola 22): registri del chip Ethernet.
pub struct Mdio<'d> {
    mdc: Flex<'d>,
    mdio: Flex<'d>,
    delay: Delay,
}

impl<'d> Mdio<'d> {
    pub fn new(mdc: impl Pin + 'd, mdio: impl Pin + 'd) -> Self {
        let mut mdc = open_pin(mdc);
        mdc.set_low();
        mdc.set_output_enable(true);
        Self { mdc, mdio: open_pin(mdio), delay: Delay::new() }
    }

    fn bit_out(&mut self, v: bool) {
        self.mdio.set_level(v.into());
        self.delay.delay_micros(2);
        self.mdc.set_high();
        self.delay.delay_micros(2);
        self.mdc.set_low();
    }

    fn bit_in(&mut self) -> bool {
        self.delay.delay_micros(2);
        let v = self.mdio.is_high();
        self.mdc.set_high();
        self.delay.delay_micros(2);
        self.mdc.set_low();
        v
    }

    pub fn read(&mut self, phy: u8, reg: u8) -> u16 {
        self.mdio.set_output_enable(true);
        for _ in 0..32 {
            self.bit_out(true);
        }
        let head = (0b0110u16 << 10) | ((phy as u16 & 31) << 5) | (reg as u16 & 31);
        for b in (0..14).rev() {
            self.bit_out((head >> b) & 1 == 1);
        }
        self.mdio.set_output_enable(false);
        self.bit_in();
        self.bit_in();
        (0..16).fold(0, |v, _| (v << 1) | self.bit_in() as u16)
    }
}
