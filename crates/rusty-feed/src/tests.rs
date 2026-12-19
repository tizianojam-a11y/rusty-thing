//! Feed scritti a mano con la forma di quelli veri (RSS 2.0 di un giornale, Atom di un canale YouTube, RSS 1.0), anche
//! rotti. I feed veri si provano con `examples/leggi.rs`, senza salvarli qui: sono testi di altri.

use super::*;

const RSS2: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:media="http://search.yahoo.com/mrss/">
<channel>
  <title>Il Giornale di Prova</title>
  <link>https://giornale.prova/</link>
  <image><title>logo</title><url>https://giornale.prova/logo.png</url></image>
  <item>
    <title>Primo &amp; ultimo</title>
    <link>https://giornale.prova/a/1</link>
    <guid isPermaLink="false">art-1</guid>
    <pubDate>Sat, 19 Dec 2026 10:00:00 +0100</pubDate>
    <dc:creator>Redazione</dc:creator>
    <description><![CDATA[<p>Un <b>riassunto</b>&nbsp;breve.</p><img src="https://giornale.prova/i/1.jpg">]]></description>
  </item>
  <item>
    <title>Con la foto allegata</title>
    <link>https://giornale.prova/a/2</link>
    <enclosure url="https://giornale.prova/i/2.mp3" type="audio/mpeg" length="1"/>
    <media:content url="https://giornale.prova/i/2.jpg" medium="image"/>
    <description>Testo &lt;i&gt;semplice&lt;/i&gt;</description>
    <content:encoded><![CDATA[<p>Il testo intero.</p>]]></content:encoded>
  </item>
</channel>
</rss>"#;

const YOUTUBE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
 <link rel="self" href="http://www.youtube.com/feeds/videos.xml?channel_id=UCprova"/>
 <id>yt:channel:prova</id>
 <yt:channelId>UCprova</yt:channelId>
 <title>Canale di Prova</title>
 <link rel="alternate" href="https://www.youtube.com/channel/UCprova"/>
 <author><name>Canale di Prova</name><uri>https://www.youtube.com/channel/UCprova</uri></author>
 <published>2020-01-01T00:00:00+00:00</published>
 <entry>
  <id>yt:video:abcdefghijk</id>
  <yt:videoId>abcdefghijk</yt:videoId>
  <yt:channelId>UCprova</yt:channelId>
  <title>Il video &quot;nuovo&quot;</title>
  <link rel="alternate" href="https://www.youtube.com/watch?v=abcdefghijk"/>
  <author><name>Canale di Prova</name><uri>https://www.youtube.com/channel/UCprova</uri></author>
  <published>2026-12-19T09:00:00+00:00</published>
  <updated>2026-12-19T09:30:00+00:00</updated>
  <media:group>
   <media:title>Il video "nuovo"</media:title>
   <media:content url="https://www.youtube.com/v/abcdefghijk?version=3" type="application/x-shockwave-flash" width="640" height="390"/>
   <media:thumbnail url="https://i2.ytimg.com/vi/abcdefghijk/hqdefault.jpg" width="480" height="360"/>
   <media:description>Prima riga
seconda riga</media:description>
   <media:community>
    <media:starRating count="10" average="5.00" min="1" max="5"/>
    <media:statistics views="12345"/>
   </media:community>
  </media:group>
 </entry>
</feed>"#;

const RSS1: &str = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <channel rdf:about="https://vecchio.prova/"><title>Vecchio</title><link>https://vecchio.prova/</link></channel>
  <item rdf:about="https://vecchio.prova/1"><title>Uno</title><link>https://vecchio.prova/1</link><dc:date>2026-12-19T10:00:00+01:00</dc:date></item>
</rdf:RDF>"#;

#[test]
fn rss_2() {
    let f = parse(RSS2.as_bytes()).unwrap();
    assert_eq!((f.kind, f.title.as_str(), f.link.as_str(), f.items.len()), (Kind::Rss2, "Il Giornale di Prova", "https://giornale.prova/", 2));
    let a = &f.items[0];
    assert_eq!((a.id.as_str(), a.title.as_str(), a.author.as_str()), ("art-1", "Primo & ultimo", "Redazione"));
    assert_eq!(a.published, Some(1_797_670_800));
    // Lo spazio che non va a capo diventa uno spazio: il testo si impagina da sé.
    assert_eq!(a.summary, "Un riassunto breve.");
    assert_eq!(a.image.as_deref(), Some("https://giornale.prova/i/1.jpg"));
    let b = &f.items[1];
    assert_eq!((b.id.as_str(), b.summary.as_str()), ("https://giornale.prova/a/2", "Il testo intero."));
    assert_eq!(b.image.as_deref(), Some("https://giornale.prova/i/2.jpg"));
}

#[test]
fn atom_di_youtube() {
    let f = parse(YOUTUBE.as_bytes()).unwrap();
    assert_eq!((f.kind, f.title.as_str(), f.link.as_str()), (Kind::Atom, "Canale di Prova", "https://www.youtube.com/channel/UCprova"));
    let v = &f.items[0];
    assert_eq!((v.video.as_deref(), v.channel.as_deref()), (Some("abcdefghijk"), Some("UCprova")));
    assert_eq!((v.title.as_str(), v.author.as_str()), ("Il video \"nuovo\"", "Canale di Prova"));
    assert_eq!((v.link.as_str(), v.id.as_str()), ("https://www.youtube.com/watch?v=abcdefghijk", "yt:video:abcdefghijk"));
    assert_eq!(v.published, Some(1_797_670_800));
    assert_eq!(v.image.as_deref(), Some("https://i2.ytimg.com/vi/abcdefghijk/hqdefault.jpg"));
    assert_eq!((v.summary.as_str(), v.views), ("Prima riga\nseconda riga", Some(12345)));
}

#[test]
fn rss_1() {
    let f = parse(RSS1.as_bytes()).unwrap();
    assert_eq!((f.kind, f.title.as_str(), f.items.len()), (Kind::Rss1, "Vecchio", 1));
    assert_eq!((f.items[0].title.as_str(), f.items[0].published), ("Uno", Some(1_797_670_800)));
}

#[test]
fn latino_e_rotti() {
    let mut latin = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><rss><channel><title>Citt\xe0 \x80</title></channel></rss>".to_vec();
    assert_eq!(parse(&latin).unwrap().title, "Città €");
    latin.insert(0, b' ');
    // Senza testata in testa vale UTF-8: il byte rotto diventa U+FFFD e il feed si legge lo stesso.
    assert!(parse(&latin).unwrap().title.contains('\u{fffd}'));
    // Tagliato a metà della seconda voce: la prima c'è.
    let cut = &RSS2[..RSS2.find("<title>Con la foto").unwrap()];
    let f = parse(cut.as_bytes()).unwrap();
    assert_eq!(f.items[0].title, "Primo & ultimo");
    assert_eq!(parse(b"<html><body>non un feed</body></html>"), None);
    assert_eq!(parse(b""), None);
    assert_eq!(parse(b"\xEF\xBB\xBF<rss><channel><title>Con BOM</title></channel></rss>").unwrap().title, "Con BOM");
}
