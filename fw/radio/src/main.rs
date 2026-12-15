//! rusty-radio: prove del Wi-Fi sulla scheda, attraverso il chip radio.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    gpio::{Level, Output, OutputConfig},
    main,
    sdmmc::{Config, SdHostController, SlotConfig},
    system::{Cpu, CpuControl},
};
use log::info;
use rusty_bsp::usb_log;
use rusty_net::{
    ip,
    service::{self, Command, Credentials, Phase, Storage},
};
use rusty_rt::{self as rt, Stack};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

static BOOT1: ConstStaticCell<esp_hal::system::Stack<4096>> = ConstStaticCell::new(esp_hal::system::Stack::new());
static LOG: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());

static NET: ConstStaticCell<Stack<8192>> = ConstStaticCell::new(Stack::new());
static STORAGE: ConstStaticCell<Storage> = ConstStaticCell::new(Storage::new());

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

    let storage = STORAGE.take();
    // Il driver del controller si crea dentro il task: le sue interruzioni sono del core che lo usa.
    rt::spawn("rete", 8, Cpu::ProCpu, NET.take(), move || {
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
        service::run(slot, Output::new(p.GPIO54, Level::High, OutputConfig::default()), storage)
    });

    let mut seen = u32::MAX;
    let mut scans = 0;
    let t = rt::now();
    let mut asked = false;
    loop {
        rt::sleep(50_000);
        let revision = service::view(|v| v.revision);
        if revision == seen {
            continue;
        }
        seen = revision;
        let ms = (rt::now() - t) / 1000;
        // Nomi e indirizzi delle reti dei vicini restano fuori dal log: basta contarle.
        let (phase, scanning, count) = service::view(|v| (v.phase, v.scanning, v.networks.len()));
        info!("{ms} ms: {phase:?}, ricerca in corso {scanning}, reti {count}");
        if phase == Phase::Idle && !scanning && scans < 2 {
            scans += 1;
            service::command(Command::Scan);
        } else if phase == Phase::Idle && !scanning && !asked {
            asked = true;
            // Una rete che non esiste: prova il giro completo di un ingresso senza password vere.
            service::command(Command::Join(Credentials::new(b"rusty-prova-inesistente", b"prova-di-nulla").expect("credenziali")));
        }
        if matches!(phase, Phase::Failed(_)) {
            info!("clock {:?}", ip::clock());
        }
    }
}
