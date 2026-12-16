//! Le funzioni che sappiamo fare, coi loro nomi nelle due lingue.

use crate::value::Tongue;

macro_rules! funcs {
    ($($id:ident $en:literal $it:literal $least:literal $most:literal $kind:ident $about_it:literal $about_en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
        #[repr(u8)]
        pub enum Func { $($id,)* }
        impl Func {
            pub const ALL: &'static [Func] = &[$(Func::$id,)*];
            const TABLE: &'static [Entry] = &[$(Entry { en: $en, it: $it, least: $least, most: $most, kind: Kind::$kind, args: [$about_it, $about_en] },)*];
        }
    };
}

struct Entry {
    en: &'static str,
    it: &'static str,
    least: u8,
    most: u8,
    kind: Kind,
    args: [&'static str; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Un valore per argomento: su una matrice si applica a ogni casella.
    Each,
    /// Prende riquadri e matrici interi.
    Whole,
    /// Come [`Kind::Whole`], e i suoi argomenti si calcolano per matrici.
    Grid,
    /// Calcola solo gli argomenti che le servono.
    Lazy,
}

funcs! {
    Sum "SUM" "SOMMA" 1 255 Whole "numeri" "numbers";
    Product "PRODUCT" "PRODOTTO" 1 255 Whole "numeri" "numbers";
    Average "AVERAGE" "MEDIA" 1 255 Whole "numeri" "numbers";
    Min "MIN" "MIN" 1 255 Whole "numeri" "numbers";
    Max "MAX" "MAX" 1 255 Whole "numeri" "numbers";
    Count "COUNT" "CONTA.NUMERI" 1 255 Whole "valori" "values";
    CountA "COUNTA" "CONTA.VALORI" 1 255 Whole "valori" "values";
    CountBlank "COUNTBLANK" "CONTA.VUOTE" 1 1 Whole "celle" "cells";
    If "IF" "SE" 1 3 Lazy "condizione; se vero; se falso" "test, if true, if false";
    Ifs "_xlfn.IFS" "PIÙ.SE" 2 254 Lazy "condizione; valore; …" "test, value, …";
    IfError "IFERROR" "SE.ERRORE" 2 2 Lazy "valore; se errore" "value, if error";
    IfNa "_xlfn.IFNA" "SE.NON.DISP." 2 2 Lazy "valore; se manca" "value, if missing";
    Switch "_xlfn.SWITCH" "SWITCH" 3 254 Lazy "valore; caso; risultato; …" "value, case, result, …";
    Choose "CHOOSE" "SCEGLI" 2 255 Lazy "numero; valori" "number, values";
    And "AND" "E" 1 255 Whole "condizioni" "tests";
    Or "OR" "O" 1 255 Whole "condizioni" "tests";
    Xor "_xlfn.XOR" "XOR" 1 255 Whole "condizioni" "tests";
    Not "NOT" "NON" 1 1 Each "condizione" "test";
    True "TRUE" "VERO" 0 0 Each "" "";
    False "FALSE" "FALSO" 0 0 Each "" "";
    SumIf "SUMIF" "SOMMA.SE" 2 3 Whole "celle; criterio; da sommare" "cells, criterion, to sum";
    SumIfs "SUMIFS" "SOMMA.PIÙ.SE" 3 255 Whole "da sommare; celle; criterio; …" "to sum, cells, criterion, …";
    CountIf "COUNTIF" "CONTA.SE" 2 2 Whole "celle; criterio" "cells, criterion";
    CountIfs "COUNTIFS" "CONTA.PIÙ.SE" 2 254 Whole "celle; criterio; …" "cells, criterion, …";
    AverageIf "AVERAGEIF" "MEDIA.SE" 2 3 Whole "celle; criterio; da mediare" "cells, criterion, to average";
    AverageIfs "AVERAGEIFS" "MEDIA.PIÙ.SE" 3 255 Whole "da mediare; celle; criterio; …" "to average, cells, criterion, …";
    MinIfs "_xlfn.MINIFS" "MIN.PIÙ.SE" 3 255 Whole "valori; celle; criterio; …" "values, cells, criterion, …";
    MaxIfs "_xlfn.MAXIFS" "MAX.PIÙ.SE" 3 255 Whole "valori; celle; criterio; …" "values, cells, criterion, …";
    SumProduct "SUMPRODUCT" "MATR.SOMMA.PRODOTTO" 1 255 Grid "matrici" "arrays";
    SumSq "SUMSQ" "SOMMA.Q" 1 255 Whole "numeri" "numbers";
    Subtotal "SUBTOTAL" "SUBTOTALE" 2 255 Whole "operazione; celle" "operation, cells";
    Abs "ABS" "ASS" 1 1 Each "numero" "number";
    Int "INT" "INT" 1 1 Each "numero" "number";
    Round "ROUND" "ARROTONDA" 2 2 Each "numero; cifre" "number, digits";
    RoundUp "ROUNDUP" "ARROTONDA.PER.ECC" 2 2 Each "numero; cifre" "number, digits";
    RoundDown "ROUNDDOWN" "ARROTONDA.PER.DIF" 2 2 Each "numero; cifre" "number, digits";
    MRound "MROUND" "ARROTONDA.MULTIPLO" 2 2 Each "numero; multiplo" "number, multiple";
    Trunc "TRUNC" "TRONCA" 1 2 Each "numero; cifre" "number, digits";
    Ceiling "CEILING" "ARROTONDA.ECCESSO" 2 2 Each "numero; multiplo" "number, multiple";
    Floor "FLOOR" "ARROTONDA.DIFETTO" 2 2 Each "numero; multiplo" "number, multiple";
    Even "EVEN" "PARI" 1 1 Each "numero" "number";
    Odd "ODD" "DISPARI" 1 1 Each "numero" "number";
    Mod "MOD" "RESTO" 2 2 Each "numero; divisore" "number, divisor";
    Quotient "QUOTIENT" "QUOZIENTE" 2 2 Each "numero; divisore" "number, divisor";
    Power "POWER" "POTENZA" 2 2 Each "numero; potenza" "number, power";
    Sqrt "SQRT" "RADQ" 1 1 Each "numero" "number";
    Exp "EXP" "EXP" 1 1 Each "numero" "number";
    Ln "LN" "LN" 1 1 Each "numero" "number";
    Log "LOG" "LOG" 1 2 Each "numero; base" "number, base";
    Log10 "LOG10" "LOG10" 1 1 Each "numero" "number";
    Pi "PI" "PI.GRECO" 0 0 Each "" "";
    Sin "SIN" "SEN" 1 1 Each "radianti" "radians";
    Cos "COS" "COS" 1 1 Each "radianti" "radians";
    Tan "TAN" "TAN" 1 1 Each "radianti" "radians";
    Asin "ASIN" "ARCSEN" 1 1 Each "numero" "number";
    Acos "ACOS" "ARCCOS" 1 1 Each "numero" "number";
    Atan "ATAN" "ARCTAN" 1 1 Each "numero" "number";
    Atan2 "ATAN2" "ARCTAN.2" 2 2 Each "x; y" "x, y";
    Sinh "SINH" "SENH" 1 1 Each "numero" "number";
    Cosh "COSH" "COSH" 1 1 Each "numero" "number";
    Tanh "TANH" "TANH" 1 1 Each "numero" "number";
    Degrees "DEGREES" "GRADI" 1 1 Each "radianti" "radians";
    Radians "RADIANS" "RADIANTI" 1 1 Each "gradi" "degrees";
    Sign "SIGN" "SEGNO" 1 1 Each "numero" "number";
    Fact "FACT" "FATTORIALE" 1 1 Each "numero" "number";
    Combin "COMBIN" "COMBINAZIONE" 2 2 Each "oggetti; scelti" "items, chosen";
    Permut "PERMUT" "PERMUTAZIONE" 2 2 Each "oggetti; scelti" "items, chosen";
    Gcd "GCD" "MCD" 1 255 Whole "numeri" "numbers";
    Lcm "LCM" "MCM" 1 255 Whole "numeri" "numbers";
    Rand "RAND" "CASUALE" 0 0 Each "" "";
    RandBetween "RANDBETWEEN" "CASUALE.TRA" 2 2 Each "minimo; massimo" "lowest, highest";
    AverageA "AVERAGEA" "MEDIA.VALORI" 1 255 Whole "valori" "values";
    Median "MEDIAN" "MEDIANA" 1 255 Whole "numeri" "numbers";
    Mode "MODE" "MODA" 1 255 Whole "numeri" "numbers";
    ModeSngl "_xlfn.MODE.SNGL" "MODA.SNGL" 1 255 Whole "numeri" "numbers";
    StDev "STDEV" "DEV.ST" 1 255 Whole "numeri" "numbers";
    StDevP "STDEVP" "DEV.ST.POP" 1 255 Whole "numeri" "numbers";
    StDevDotS "_xlfn.STDEV.S" "DEV.ST.C" 1 255 Whole "numeri" "numbers";
    StDevDotP "_xlfn.STDEV.P" "DEV.ST.P" 1 255 Whole "numeri" "numbers";
    Var "VAR" "VAR" 1 255 Whole "numeri" "numbers";
    VarP "VARP" "VAR.POP" 1 255 Whole "numeri" "numbers";
    VarDotS "_xlfn.VAR.S" "VAR.C" 1 255 Whole "numeri" "numbers";
    VarDotP "_xlfn.VAR.P" "VAR.P" 1 255 Whole "numeri" "numbers";
    GeoMean "GEOMEAN" "MEDIA.GEOMETRICA" 1 255 Whole "numeri" "numbers";
    Large "LARGE" "GRANDE" 2 2 Whole "numeri; posto" "numbers, position";
    Small "SMALL" "PICCOLO" 2 2 Whole "numeri; posto" "numbers, position";
    Rank "RANK" "RANGO" 2 3 Whole "numero; numeri; ordine" "number, numbers, order";
    RankEq "_xlfn.RANK.EQ" "RANGO.UG" 2 3 Whole "numero; numeri; ordine" "number, numbers, order";
    Percentile "PERCENTILE" "PERCENTILE" 2 2 Whole "numeri; percentuale" "numbers, percent";
    PercentileInc "_xlfn.PERCENTILE.INC" "INC.PERCENTILE" 2 2 Whole "numeri; percentuale" "numbers, percent";
    Quartile "QUARTILE" "QUARTILE" 2 2 Whole "numeri; quarto" "numbers, quarter";
    QuartileInc "_xlfn.QUARTILE.INC" "INC.QUARTILE" 2 2 Whole "numeri; quarto" "numbers, quarter";
    Correl "CORREL" "CORRELAZIONE" 2 2 Whole "y; x" "y, x";
    Slope "SLOPE" "PENDENZA" 2 2 Whole "y; x" "y, x";
    Intercept "INTERCEPT" "INTERCETTA" 2 2 Whole "y; x" "y, x";
    Forecast "FORECAST" "PREVISIONE" 3 3 Whole "x; y note; x note" "x, known y, known x";
    IsBlank "ISBLANK" "VAL.VUOTO" 1 1 Each "valore" "value";
    IsError "ISERROR" "VAL.ERRORE" 1 1 Each "valore" "value";
    IsErr "ISERR" "VAL.ERR" 1 1 Each "valore" "value";
    IsNa "ISNA" "VAL.NON.DISP" 1 1 Each "valore" "value";
    IsNumber "ISNUMBER" "VAL.NUMERO" 1 1 Each "valore" "value";
    IsText "ISTEXT" "VAL.TESTO" 1 1 Each "valore" "value";
    IsNonText "ISNONTEXT" "VAL.NON.TESTO" 1 1 Each "valore" "value";
    IsLogical "ISLOGICAL" "VAL.LOGICO" 1 1 Each "valore" "value";
    IsRef "ISREF" "VAL.RIF" 1 1 Whole "riferimento" "reference";
    IsEven "ISEVEN" "VAL.PARI" 1 1 Each "numero" "number";
    IsOdd "ISODD" "VAL.DISPARI" 1 1 Each "numero" "number";
    N "N" "NUM" 1 1 Each "valore" "value";
    Na "NA" "NON.DISP" 0 0 Each "" "";
    Type "TYPE" "TIPO" 1 1 Whole "valore" "value";
    Left "LEFT" "SINISTRA" 1 2 Each "testo; lettere" "text, letters";
    Right "RIGHT" "DESTRA" 1 2 Each "testo; lettere" "text, letters";
    Mid "MID" "STRINGA.ESTRAI" 3 3 Each "testo; inizio; lettere" "text, start, letters";
    Len "LEN" "LUNGHEZZA" 1 1 Each "testo" "text";
    Upper "UPPER" "MAIUSC" 1 1 Each "testo" "text";
    Lower "LOWER" "MINUSC" 1 1 Each "testo" "text";
    Proper "PROPER" "MAIUSC.INIZ" 1 1 Each "testo" "text";
    Trim "TRIM" "ANNULLA.SPAZI" 1 1 Each "testo" "text";
    Clean "CLEAN" "LIBERA" 1 1 Each "testo" "text";
    Concatenate "CONCATENATE" "CONCATENA" 1 255 Each "testi" "texts";
    Concat "_xlfn.CONCAT" "CONCAT" 1 255 Whole "testi" "texts";
    TextJoin "_xlfn.TEXTJOIN" "TESTO.UNISCI" 3 255 Whole "fra l'uno e l'altro; salta vuoti; testi" "between, skip empty, texts";
    Find "FIND" "TROVA" 2 3 Each "cosa; testo; inizio" "what, text, start";
    Search "SEARCH" "RICERCA" 2 3 Each "cosa; testo; inizio" "what, text, start";
    Replace "REPLACE" "RIMPIAZZA" 4 4 Each "testo; inizio; lettere; nuovo" "text, start, letters, new";
    Substitute "SUBSTITUTE" "SOSTITUISCI" 3 4 Each "testo; cosa; nuovo; quale" "text, what, new, which";
    Rept "REPT" "RIPETI" 2 2 Each "testo; volte" "text, times";
    Text "TEXT" "TESTO" 2 2 Each "valore; formato" "value, format";
    ToNumber "VALUE" "VALORE" 1 1 Each "testo" "text";
    Exact "EXACT" "IDENTICO" 2 2 Each "testo; testo" "text, text";
    Char "CHAR" "CODICE.CARATT" 1 1 Each "numero" "number";
    Code "CODE" "CODICE" 1 1 Each "testo" "text";
    Fixed "FIXED" "FISSO" 1 3 Each "numero; cifre; senza punti" "number, digits, no commas";
    T "T" "T" 1 1 Each "valore" "value";
    Hyperlink "HYPERLINK" "COLLEG.IPERTESTUALE" 1 2 Each "indirizzo; testo" "address, text";
    VLookup "VLOOKUP" "CERCA.VERT" 3 4 Whole "cosa; tabella; colonna; circa" "what, table, column, nearest";
    HLookup "HLOOKUP" "CERCA.ORIZZ" 3 4 Whole "cosa; tabella; riga; circa" "what, table, row, nearest";
    Lookup "LOOKUP" "CERCA" 2 3 Grid "cosa; dove; risultati" "what, where, results";
    XLookup "_xlfn.XLOOKUP" "CERCA.X" 3 6 Whole "cosa; dove; risultati; se manca" "what, where, results, if missing";
    Index "INDEX" "INDICE" 2 4 Whole "celle; riga; colonna" "cells, row, column";
    Match "MATCH" "CONFRONTA" 2 3 Whole "cosa; dove; 0 esatto" "what, where, 0 exact";
    Row "ROW" "RIF.RIGA" 0 1 Whole "cella" "cell";
    Column "COLUMN" "RIF.COLONNA" 0 1 Whole "cella" "cell";
    Rows "ROWS" "RIGHE" 1 1 Whole "celle" "cells";
    Columns "COLUMNS" "COLONNE" 1 1 Whole "celle" "cells";
    Offset "OFFSET" "SCARTO" 3 5 Whole "cella; righe; colonne; altezza; larghezza" "cell, rows, columns, height, width";
    Indirect "INDIRECT" "INDIRETTO" 1 2 Whole "indirizzo" "address";
    Address "ADDRESS" "INDIRIZZO" 2 5 Each "riga; colonna; tipo" "row, column, kind";
    Transpose "TRANSPOSE" "MATR.TRASPOSTA" 1 1 Grid "celle" "cells";
    Today "TODAY" "OGGI" 0 0 Each "" "";
    Now "NOW" "ADESSO" 0 0 Each "" "";
    Date "DATE" "DATA" 3 3 Each "anno; mese; giorno" "year, month, day";
    Time "TIME" "ORARIO" 3 3 Each "ore; minuti; secondi" "hours, minutes, seconds";
    Year "YEAR" "ANNO" 1 1 Each "data" "date";
    Month "MONTH" "MESE" 1 1 Each "data" "date";
    Day "DAY" "GIORNO" 1 1 Each "data" "date";
    Hour "HOUR" "ORA" 1 1 Each "ora" "time";
    Minute "MINUTE" "MINUTO" 1 1 Each "ora" "time";
    Second "SECOND" "SECONDO" 1 1 Each "ora" "time";
    Weekday "WEEKDAY" "GIORNO.SETTIMANA" 1 2 Each "data; tipo" "date, kind";
    WeekNum "WEEKNUM" "NUM.SETTIMANA" 1 2 Each "data; tipo" "date, kind";
    IsoWeekNum "_xlfn.ISOWEEKNUM" "NUM.SETTIMANA.ISO" 1 1 Each "data" "date";
    EDate "EDATE" "DATA.MESE" 2 2 Each "data; mesi" "date, months";
    EoMonth "EOMONTH" "FINE.MESE" 2 2 Each "data; mesi" "date, months";
    NetworkDays "NETWORKDAYS" "GIORNI.LAVORATIVI.TOT" 2 3 Whole "da; a; feste" "from, to, holidays";
    WorkDay "WORKDAY" "GIORNO.LAVORATIVO" 2 3 Whole "da; giorni; feste" "from, days, holidays";
    DateDif "DATEDIF" "DATA.DIFF" 3 3 Each "da; a; unità" "from, to, unit";
    Days "_xlfn.DAYS" "GIORNI" 2 2 Each "a; da" "to, from";
    Days360 "DAYS360" "GIORNO360" 2 3 Each "da; a; europeo" "from, to, European";
    YearFrac "YEARFRAC" "FRAZIONE.ANNO" 2 3 Each "da; a; base" "from, to, basis";
    DateValue "DATEVALUE" "DATA.VALORE" 1 1 Each "testo" "text";
    TimeValue "TIMEVALUE" "ORARIO.VALORE" 1 1 Each "testo" "text";
    Pmt "PMT" "RATA" 3 5 Each "tasso; rate; capitale; finale; inizio" "rate, payments, principal, final, beginning";
    Ipmt "IPMT" "INTERESSI" 4 6 Each "tasso; rata; rate; capitale" "rate, payment, payments, principal";
    Ppmt "PPMT" "P.RATA" 4 6 Each "tasso; rata; rate; capitale" "rate, payment, payments, principal";
    Fv "FV" "VAL.FUT" 3 5 Each "tasso; rate; rata; capitale" "rate, payments, payment, principal";
    Pv "PV" "VA" 3 5 Each "tasso; rate; rata; finale" "rate, payments, payment, final";
    NPer "NPER" "NUM.RATE" 3 5 Each "tasso; rata; capitale" "rate, payment, principal";
    Rate "RATE" "TASSO" 3 6 Each "rate; rata; capitale" "payments, payment, principal";
    Npv "NPV" "VAN" 2 255 Whole "tasso; valori" "rate, values";
    Irr "IRR" "TIR.COST" 1 2 Whole "valori; stima" "values, guess";
    Sln "SLN" "AMMORT.COST" 3 3 Each "costo; residuo; anni" "cost, salvage, years";
}

impl Func {
    fn entry(self) -> &'static Entry {
        &Self::TABLE[self as usize]
    }

    pub fn name(self, t: Tongue) -> &'static str {
        let e = self.entry();
        match t {
            Tongue::File => e.en,
            Tongue::It => e.it,
            Tongue::En => e.en.strip_prefix("_xlfn.").unwrap_or(e.en),
        }
    }

    pub fn kind(self) -> Kind {
        self.entry().kind
    }

    /// Cosa vuole, in parole: `numero; cifre`.
    pub fn wants(self, t: Tongue) -> &'static str {
        self.entry().args[usize::from(t != Tongue::It)]
    }

    pub fn takes(self, args: usize) -> bool {
        let e = self.entry();
        (e.least as usize..=e.most as usize).contains(&args)
    }

    /// Il suo risultato cambia anche se non si tocca niente.
    pub fn restless(self) -> bool {
        matches!(self, Self::Today | Self::Now | Self::Rand | Self::RandBetween | Self::Offset | Self::Indirect)
    }

    /// Per nome, nella lingua data; chi scrive in italiano può usare anche i nomi inglesi.
    pub fn find(name: &str, t: Tongue) -> Option<Self> {
        let bare = name.strip_prefix("_xlfn.").unwrap_or(name);
        // Maiuscole e minuscole anche per la Ù di PIÙ.
        let same = |a: &str| a.len() == bare.len() && a.chars().zip(bare.chars()).all(|(a, b)| a == b || a.to_lowercase().eq(b.to_lowercase()));
        let by = |t: Tongue| Self::ALL.iter().copied().find(|f| same(f.name(t)));
        (if t == Tongue::It { by(t) } else { None }).or_else(|| by(Tongue::En))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_is_found_by_its_names() {
        for f in Func::ALL {
            for t in [Tongue::File, Tongue::It, Tongue::En] {
                assert_eq!(Func::find(f.name(t), t), Some(*f), "{}", f.name(t));
            }
        }
        assert_eq!(Func::find("più.se", Tongue::It), Some(Func::Ifs));
        assert_eq!(Func::find("xyz", Tongue::It), None);
    }
}
