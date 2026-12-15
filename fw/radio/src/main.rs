//! rusty-radio: prove del Wi-Fi sulla scheda, attraverso il chip radio.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::{
    Async,
    clock::CpuClock,
    gpio::{Level, Output, OutputConfig},
    main,
    sdmmc::{Config, SdHostController, Slot, SlotConfig},
    system::{Cpu, CpuControl},
};
use log::{error, info};
use rusty_bsp::usb_log;
use rusty_hosted::frame::Assembler;
use rusty_net::{
    link::{Buffers, Error, Link},
    wifi::Wifi,
};
use rusty_rt::{self as rt, Stack};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

static BOOT1: ConstStaticCell<esp_hal::system::Stack<4096>> = ConstStaticCell::new(esp_hal::system::Stack::new());
static LOG: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());

static BUFFERS: ConstStaticCell<Buffers> = ConstStaticCell::new(Buffers::new());
static ASSEMBLER: ConstStaticCell<Assembler> = ConstStaticCell::new(Assembler::new());

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    esp_hal::delay::Delay::new().delay_millis(1500);
    rt::start(10);
    let mut cpu = CpuControl::new(p.CPU_CTRL);
    let _core1 = cpu.start_app_core(BOOT1.take(), || rt::run_second_core()).expect("secondo core");
    rt::spawn("log", 2, Cpu::ProCpu, LOG.take(), || rt::block_on(usb_log::pump()));
    info!("rusty-thing  |  chip radio");

    let host = SdHostController::new(p.SDHOST, Config::default()).expect("controller SDIO");
    let slot = host
        .slot::<1>(SlotConfig::default())
        .expect("slot 1")
        .with_clk(p.GPIO18)
        .with_cmd(p.GPIO19)
        .with_data0(p.GPIO14)
        .with_data1(p.GPIO15)
        .with_data2(p.GPIO16)
        .with_data3(p.GPIO17)
        .into_async();
    let mut reset = Output::new(p.GPIO54, Level::High, OutputConfig::default());
    if let Err(e) = run(slot, &mut reset) {
        error!("radio: {e:?}");
    }
    loop {
        rt::sleep(1_000_000);
    }
}

fn run(slot: Slot<'_, 1, Async>, reset: &mut Output) -> Result<(), Error> {
    let t = rt::now();
    let link = Link::open(slot, reset, BUFFERS.take())?;
    info!("C6: pronto in {} ms, {:?}", (rt::now() - t) / 1000, link.chip());
    let t = rt::now();
    let mut wifi = Wifi::start(link, ASSEMBLER.take())?;
    info!("radio accesa in {} ms; firmware del C6 {:?}", (rt::now() - t) / 1000, wifi.version()?);
    for round in 1..=3 {
        let t = rt::now();
        // Nomi e indirizzi delle reti dei vicini restano fuori dal log: basta contarle.
        let (mut best, mut shown) = (i8::MIN, 0);
        let n = wifi.scan(|net| {
            (best, shown) = (best.max(net.signal), shown + 1);
            info!("  nome di {} byte, canale {}, {} dBm, {:?}", net.name().len(), net.channel, net.signal, net.security);
        })?;
        info!("ricerca {round}: {n} reti ({shown} lette) in {} ms, la piu' forte {best} dBm", (rt::now() - t) / 1000);
    }
    info!("traffico: {:?}", wifi.link().traffic);
    Ok(())
}
