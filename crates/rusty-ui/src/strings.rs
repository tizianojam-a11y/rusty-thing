//! Ogni scritta dell'interfaccia, in tutte le lingue, in una tabella sola.

/// Le lingue del sistema. Il numero è quello che si salva nelle impostazioni e che le app ricevono in
/// `Start::language`: non cambia mai.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Lang {
    It = 0,
    En = 1,
    De = 2,
    Fr = 3,
    Es = 4,
    Zh = 5,
    Ru = 6,
}

impl Lang {
    pub const ALL: [Self; 7] = [Self::It, Self::En, Self::De, Self::Fr, Self::Es, Self::Zh, Self::Ru];
    /// Quelle che si possono scegliere: le parole ci sono tutte, e i caratteri per disegnarle. Le altre arrivano con le
    /// traduzioni (passo L5 del piano).
    pub const READY: [Self; 2] = [Self::It, Self::En];

    pub const fn code(self) -> u8 {
        self as u8
    }

    /// La lingua di un numero salvato; uno sconosciuto vale italiano, come all'inizio.
    pub const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::En,
            2 => Self::De,
            3 => Self::Fr,
            4 => Self::Es,
            5 => Self::Zh,
            6 => Self::Ru,
            _ => Self::It,
        }
    }

    /// La lingua in cui ci sono le parole: finché una lingua non è tradotta, si legge in inglese.
    pub const fn words(self) -> Self {
        match self {
            Self::It => Self::It,
            _ => Self::En,
        }
    }

    /// Se i decimali si separano con la virgola (1,5) invece che col punto (1.5).
    pub const fn comma(self) -> bool {
        !matches!(self, Self::En | Self::Zh)
    }

    /// Il nome della lingua, nella lingua stessa: chi ha sbagliato scelta lo riconosce comunque.
    pub const fn name(self) -> &'static str {
        match self {
            Self::It => "Italiano",
            Self::En => "English",
            Self::De => "Deutsch",
            Self::Fr => "Français",
            Self::Es => "Español",
            Self::Zh => "中文",
            Self::Ru => "Русский",
        }
    }
}

/// Le voci di testo dell'interfaccia. Le parole stanno in un file per lingua (`strings/`): italiano e inglese hanno ogni
/// voce, e il compilatore lo controlla; le altre lingue arrivano voce per voce, e finché una manca si legge in inglese.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Text {
    Settings,
    Brightness,
    Language,
    Wifi,
    Screen,
    Clock,
    ZoneCentral,
    ZoneWestern,
    ZoneEastern,
    ZoneUtc,
    ZoneNote,
    SummerTime,
    TimeUnknown,
    TimeNeedsWifi,
    TimeAsking,
    TimeNoAnswer,
    TimeAgain,
    Sound,
    Camera,
    Power,
    Controls,
    Privacy,
    Wired,
    Developer,
    Storage,
    CardLooking,
    CardMissing,
    CardFaulty,
    CardOut,
    CardRemove,
    CardUse,
    CardEmpty,
    CardNote,
    CardHome,
    CardFormat,
    CardFormatting,
    CardUnfinished,
    CardKeepIn,
    CardFormatAgain,
    CardErase,
    CardEraseAll,
    EraseAll,
    CardInsert,
    CardTryAgain,
    FreeOf,
    FormatUnreadable,
    FormatUnknown,
    VolumeBroken,
    CameraLight,
    Contrast,
    ColorAmount,
    Warmth,
    Mirror,
    Restore,
    Exposure,
    Gain,
    LightSeen,
    CameraStarting,
    CameraMissing,
    CameraNote,
    Ready,
    Fell,
    FlawNoCard,
    FlawCard,
    FlawNoProgram,
    FlawTwin,
    ToBuild,
    NeedsDriver,
    NeedsSpeaker,
    NeedsBattery,
    System,
    ScreenOff,
    ScreenOffNote,
    Never,
    Processor,
    Memory,
    Address,
    UpTime,
    AfterError,
    Restart,
    RestartSure,
    Restarting,
    Open,
    Version,
    Contents,
    Suite,
    InSystem,
    NotYet,
    Networks,
    NoNetworks,
    Scan,
    Scanning,
    NotConnected,
    PickOne,
    Connecting,
    Connected,
    Failed,
    WrongPassword,
    NotFound,
    NoAnswer,
    OtherFailure,
    Disconnect,
    Forget,
    Cancel,
    PasswordFor,
    MinLength,
    Connect,
    Rename,
    Next,
    NewLine,
    Space,
    Bluetooth,
    Nearby,
    Devices,
    Nameless,
    PickGamepad,
    TurnOn,
    PadSilent,
    PairingFailed,
    Retry,
    RadioSilent,
    Keyboard,
    Mouse,
    Gamepad,
    InputDevice,
    Audio,
    Watch,
    Phone,
    Computer,
    Cast,
    CastBoth,
    CastVideo,
    CastAudio,
    CastNone,
    Output,
    SpeakerBuiltIn,
    PhonesUsb,
    Volume,
    Mute,
    Microphone,
    MicTablet,
    MicPhones,
    SystemSounds,
    SoundNote,
}

mod it;
mod en;
mod de;
mod fr;
mod es;
mod zh;
mod ru;

impl Text {
    pub const ALL: &[Self] = &[Self::Settings, Self::Brightness, Self::Language, Self::Wifi, Self::Screen, Self::Clock, Self::ZoneCentral, Self::ZoneWestern, Self::ZoneEastern, Self::ZoneUtc, Self::ZoneNote, Self::SummerTime, Self::TimeUnknown, Self::TimeNeedsWifi, Self::TimeAsking, Self::TimeNoAnswer, Self::TimeAgain, Self::Sound, Self::Camera, Self::Power, Self::Controls, Self::Privacy, Self::Wired, Self::Developer, Self::Storage, Self::CardLooking, Self::CardMissing, Self::CardFaulty, Self::CardOut, Self::CardRemove, Self::CardUse, Self::CardEmpty, Self::CardNote, Self::CardHome, Self::CardFormat, Self::CardFormatting, Self::CardUnfinished, Self::CardKeepIn, Self::CardFormatAgain, Self::CardErase, Self::CardEraseAll, Self::EraseAll, Self::CardInsert, Self::CardTryAgain, Self::FreeOf, Self::FormatUnreadable, Self::FormatUnknown, Self::VolumeBroken, Self::CameraLight, Self::Contrast, Self::ColorAmount, Self::Warmth, Self::Mirror, Self::Restore, Self::Exposure, Self::Gain, Self::LightSeen, Self::CameraStarting, Self::CameraMissing, Self::CameraNote, Self::Ready, Self::Fell, Self::FlawNoCard, Self::FlawCard, Self::FlawNoProgram, Self::FlawTwin, Self::ToBuild, Self::NeedsDriver, Self::NeedsSpeaker, Self::NeedsBattery, Self::System, Self::ScreenOff, Self::ScreenOffNote, Self::Never, Self::Processor, Self::Memory, Self::Address, Self::UpTime, Self::AfterError, Self::Restart, Self::RestartSure, Self::Restarting, Self::Open, Self::Version, Self::Contents, Self::Suite, Self::InSystem, Self::NotYet, Self::Networks, Self::NoNetworks, Self::Scan, Self::Scanning, Self::NotConnected, Self::PickOne, Self::Connecting, Self::Connected, Self::Failed, Self::WrongPassword, Self::NotFound, Self::NoAnswer, Self::OtherFailure, Self::Disconnect, Self::Forget, Self::Cancel, Self::PasswordFor, Self::MinLength, Self::Connect, Self::Rename, Self::Next, Self::NewLine, Self::Space, Self::Bluetooth, Self::Nearby, Self::Devices, Self::Nameless, Self::PickGamepad, Self::TurnOn, Self::PadSilent, Self::PairingFailed, Self::Retry, Self::RadioSilent, Self::Keyboard, Self::Mouse, Self::Gamepad, Self::InputDevice, Self::Audio, Self::Watch, Self::Phone, Self::Computer, Self::Cast, Self::CastBoth, Self::CastVideo, Self::CastAudio, Self::CastNone, Self::Output, Self::SpeakerBuiltIn, Self::PhonesUsb, Self::Volume, Self::Mute, Self::Microphone, Self::MicTablet, Self::MicPhones, Self::SystemSounds, Self::SoundNote];

    pub const fn get(self, lang: Lang) -> &'static str {
        let other = match lang {
            Lang::It => return it::word(self),
            Lang::En => return en::word(self),
            Lang::De => de::word(self),
            Lang::Fr => fr::word(self),
            Lang::Es => es::word(self),
            Lang::Zh => zh::word(self),
            Lang::Ru => ru::word(self),
        };
        match other {
            Some(w) => w,
            None => en::word(self),
        }
    }

    /// La parola nella lingua, se c'è già: senza ripiegare sull'inglese.
    pub const fn translated(self, lang: Lang) -> Option<&'static str> {
        match lang {
            Lang::It => Some(it::word(self)),
            Lang::En => Some(en::word(self)),
            Lang::De => de::word(self),
            Lang::Fr => fr::word(self),
            Lang::Es => es::word(self),
            Lang::Zh => zh::word(self),
            Lang::Ru => ru::word(self),
        }
    }
}

/// Per lingua delle parole ([`Lang::words`]), dal lunedì.
pub const WEEKDAYS: [[&str; 7]; 2] = [
    ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"],
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
];

/// Per lingua delle parole ([`Lang::words`]).
pub const MONTHS: [[&str; 12]; 2] = [
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{BODY, REPLACEMENT};

    /// Le lingue che si scelgono hanno ogni voce nelle loro parole; per le altre si dice quante ne mancano.
    #[test]
    fn le_lingue_pronte_hanno_tutte_le_voci() {
        for lang in Lang::ALL {
            let missing = Text::ALL.iter().filter(|t| t.translated(lang).is_none()).count();
            assert!(missing == 0 || !Lang::READY.contains(&lang), "{lang:?}: mancano {missing} voci");
            std::println!("{}: {} voci su {}", lang.name(), Text::ALL.len() - missing, Text::ALL.len());
        }
    }

    #[test]
    fn i_numeri_delle_lingue_non_cambiano() {
        // Quelli salvati prima delle sette lingue restano gli stessi.
        assert_eq!((Lang::from_code(0), Lang::from_code(1)), (Lang::It, Lang::En));
        for (i, lang) in Lang::ALL.into_iter().enumerate() {
            assert_eq!((lang.code() as usize, Lang::from_code(lang.code())), (i, lang));
        }
        assert_eq!(Lang::from_code(7), Lang::It);
        assert_eq!(Lang::from_code(255), Lang::It);
    }

    #[test]
    fn chi_non_ha_ancora_le_parole_legge_l_inglese() {
        assert_eq!(Text::Settings.get(Lang::De), "Settings");
        assert_eq!(Text::Settings.get(Lang::Zh), Text::Settings.get(Lang::En));
        assert_eq!(Text::Settings.get(Lang::It), "Impostazioni");
        assert!(Lang::READY.iter().all(|l| l.words() == *l));
        let comma: [bool; 7] = Lang::ALL.map(Lang::comma);
        assert_eq!(comma, [true, false, true, true, true, false, true]);
    }

    #[test]
    fn every_string_exists_and_can_be_drawn() {
        for lang in Lang::ALL {
            for t in Text::ALL {
                let s = t.get(lang);
                assert!(!s.is_empty());
                assert!(s.chars().all(|c| BODY.glyph(c).at != BODY.glyph(REPLACEMENT).at), "{s:?}");
            }
        }
    }
}
