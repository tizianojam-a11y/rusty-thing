//! Risposte scritte a mano con la forma di quelle vere del dicembre 2026 (prima pagina, pagina dopo, forma nuova).

use super::*;

const FIRST: &str = r#"{"responseContext":{},"estimatedResults":"1000",
"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[
 {"itemSectionRenderer":{"contents":[
  {"videoRenderer":{"videoId":"AAAAAAAAAAA","thumbnail":{"thumbnails":[{"url":"https://i.ytimg.com/vi/AAAAAAAAAAA/hq720.jpg","width":360,"height":202}]},
   "title":{"runs":[{"text":"Ruggine "},{"text":"in 100 secondi"}]},
   "longBylineText":{"runs":[{"text":"Canale \"Uno\"","navigationEndpoint":{"browseEndpoint":{"browseId":"UCuno"}}}]},
   "publishedTimeText":{"simpleText":"5 anni fa"},"lengthText":{"simpleText":"2:29"},
   "viewCountText":{"simpleText":"2.771.680 visualizzazioni"},
   "ownerText":{"runs":[{"text":"Canale \"Uno\"","navigationEndpoint":{"browseEndpoint":{"browseId":"UCuno"}}}]}}},
  {"videoRenderer":{"videoId":"BBBBBBBBBBB","title":{"simpleText":"In diretta \u00e8 bello"},
   "shortBylineText":{"runs":[{"text":"Due","navigationEndpoint":{"browseEndpoint":{"browseId":"UCdue"}}}]},
   "viewCountText":{"runs":[{"text":"1.234"},{"text":" spettatori"}]}}},
  {"adSlotRenderer":{"videoId":"pubblicita"}}
 ]}},
 {"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"GETTONE1","request":"CONTINUATION_REQUEST_TYPE_SEARCH"}}}}
]}}}}}"#;

const NEXT: &str = r#"{"header":{"searchHeaderRenderer":{"chipBar":{"chipCloudRenderer":{"chips":[{"chipCloudChipRenderer":{
 "navigationEndpoint":{"continuationCommand":{"token":"FILTRO_SHORTS","request":"CONTINUATION_REQUEST_TYPE_SEARCH"}}}}]}}}},
 "onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[
 {"itemSectionRenderer":{"contents":[{"videoRenderer":{"videoId":"CCCCCCCCCCC","title":{"runs":[{"text":"Tre"}]},"lengthText":{"simpleText":"1:02:03"},"viewCountText":{"simpleText":"1,234 views"}}}]}},
 {"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"GETTONE2"}}}}]}}]}"#;

const LOCKUP: &str = r#"{"contents":[{"lockupViewModel":{"contentId":"DDDDDDDDDDD","contentType":"LOCKUP_CONTENT_TYPE_VIDEO",
 "contentImage":{"thumbnailViewModel":{"overlays":[{"thumbnailBottomOverlayViewModel":{"badges":[{"thumbnailBadgeViewModel":{"text":"10:05"}}]}}]}},
 "metadata":{"lockupMetadataViewModel":{"title":{"content":"Nuova forma"},"metadata":{"contentMetadataViewModel":{"metadataRows":[
  {"metadataParts":[{"text":{"content":"Quattro","commandRuns":[{"onTap":{"innertubeCommand":{"browseEndpoint":{"browseId":"UCquattro"}}}}]}}]},
  {"metadataParts":[{"text":{"content":"12.345 visualizzazioni"}},{"text":{"content":"2 giorni fa"}}]}]}}}}}},
 {"lockupViewModel":{"contentId":"PLlista","contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST"}}]}"#;

#[test]
fn prima_pagina() {
    let p = parse_search(FIRST);
    assert_eq!(p.next.as_deref(), Some("GETTONE1"));
    assert_eq!(p.videos.len(), 2);
    let a = &p.videos[0];
    assert_eq!((a.id.as_str(), a.title.as_str(), a.channel.as_str(), a.channel_id.as_str()), ("AAAAAAAAAAA", "Ruggine in 100 secondi", "Canale \"Uno\"", "UCuno"));
    assert_eq!((a.length, a.views, a.age.as_str()), (Some(149), Some(2_771_680), "5 anni fa"));
    assert_eq!(a.thumbnail(), "https://i.ytimg.com/vi/AAAAAAAAAAA/mqdefault.jpg");
    let b = &p.videos[1];
    assert_eq!((b.title.as_str(), b.channel_id.as_str(), b.length, b.views), ("In diretta è bello", "UCdue", None, Some(1234)));
}

#[test]
fn pagina_dopo_e_forma_nuova() {
    let p = parse_search(NEXT);
    assert_eq!((p.videos[0].length, p.videos[0].views, p.next.as_deref()), (Some(3723), Some(1234), Some("GETTONE2")));
    let p = parse_search(LOCKUP);
    assert_eq!(p.videos.len(), 1);
    let d = &p.videos[0];
    assert_eq!((d.id.as_str(), d.title.as_str(), d.channel.as_str(), d.channel_id.as_str()), ("DDDDDDDDDDD", "Nuova forma", "Quattro", "UCquattro"));
    assert_eq!((d.length, d.views, d.age.as_str()), (Some(605), Some(12_345), "2 giorni fa"));
    assert_eq!(parse_search("non json"), Page::default());
}

#[test]
fn richieste() {
    assert_eq!(
        search_body("a \"b\"\n", None, "it", "IT"),
        r#"{"context":{"client":{"clientName":"WEB","clientVersion":"2.20260708.00.00","hl":"it","gl":"IT","timeZone":"UTC","utcOffsetMinutes":0}},"query":"a \"b\"\u000a","params":"EgIQAfABAQ=="}"#
    );
    assert!(search_body("", Some("GT"), "en", "US").ends_with(r#""continuation":"GT"}"#));
    assert_eq!(long_videos_feed("UCabc"), "https://www.youtube.com/feeds/videos.xml?playlist_id=UULFabc");
    assert_eq!((duration("2:29"), duration("diretta"), duration("12")), (Some(149), None, None));
    assert_eq!((count("Nessuna visualizzazione"), count("1,2 Mln di visualizzazioni")), (None, Some(12)));
}

#[test]
fn lingue_del_sistema() {
    // Numerate come `Start::language`; un numero sconosciuto vale italiano, come nel sistema.
    let all: alloc::vec::Vec<_> = (0..8).map(locale).collect();
    assert_eq!(all, [("it", "IT"), ("en", "US"), ("de", "DE"), ("fr", "FR"), ("es", "ES"), ("zh-CN", "SG"), ("ru", "RU"), ("it", "IT")]);
}

#[test]
fn prima_la_lingua_del_sistema() {
    let v = |id: &str, title: &str| Video { id: id.into(), title: title.into(), ..Video::default() };
    let mut list = [v("1", "How to cook pasta"), v("2", "Come cucinare la pasta perfetta"), v("3", "Pasta 4K"), v("4", "La pasta che non scuoce")];
    prefer(&mut list, 0);
    assert_eq!(list.iter().map(|v| v.id.as_str()).collect::<alloc::vec::Vec<_>>(), ["2", "4", "1", "3"]);
    prefer(&mut list, 1);
    assert_eq!(list[0].id, "1");
}

/// La forma della risposta di `player` col cliente Android (dicembre 2026), scritta a mano: gli indirizzi veri portano
/// l'IP di chi chiede.
const PLAYER: &str = r#"{"responseContext":{},"playabilityStatus":{"status":"OK","playableInEmbed":true},
"streamingData":{"expiresInSeconds":"21540","adaptiveFormats":[
 {"itag":134,"url":"https://rr1.example/videoplayback?id=1&itag=134","mimeType":"video/mp4; codecs=\"avc1.4D401E\"","bitrate":450863,"width":640,"height":360,
  "initRange":{"start":"0","end":"740"},"indexRange":{"start":"741","end":"1228"},"contentLength":"8390921","fps":25},
 {"itag":135,"url":"https://rr1.example/videoplayback?id=1&itag=135","mimeType":"video/mp4; codecs=\"avc1.4D401E\"","bitrate":690764,"width":854,"height":480,"contentLength":"14103519","fps":25},
 {"itag":160,"url":"https://rr1.example/videoplayback?id=1&itag=160","mimeType":"video/mp4; codecs=\"avc1.4D400C\"","bitrate":109973,"width":256,"height":144,"contentLength":"2058142","fps":25},
 {"itag":278,"url":"https://rr1.example/videoplayback?id=1&itag=278","mimeType":"video/webm; codecs=\"vp9\"","bitrate":95000,"width":256,"height":144},
 {"itag":139,"url":"https://rr1.example/videoplayback?id=1&itag=139","mimeType":"audio/mp4; codecs=\"mp4a.40.5\"","bitrate":50152},
 {"itag":140,"url":"https://rr1.example/videoplayback?id=1&itag=140","mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":130677,
  "initRange":{"start":"0","end":"722"},"indexRange":{"start":"723","end":"1018"},"contentLength":"3449447"},
 {"itag":251,"signatureCipher":"s=AB&url=https%3A%2F%2Fx","mimeType":"audio/webm; codecs=\"opus\"","bitrate":140000}]},
"videoDetails":{"videoId":"AAAAAAAAAAA","title":"Ruggine \u00e8 bella","lengthSeconds":"213","channelId":"UCuno","shortDescription":"Riga uno\nRiga due",
 "viewCount":"1234567","author":"Canale Uno","isLiveContent":false}}"#;

#[test]
fn dettagli_e_flussi() {
    let d = watch::parse_details(PLAYER).unwrap();
    assert_eq!((d.video.id.as_str(), d.video.title.as_str(), d.video.channel.as_str()), ("AAAAAAAAAAA", "Ruggine è bella", "Canale Uno"));
    assert_eq!((d.video.length, d.video.views, d.live, d.playable.clone()), (Some(213), Some(1_234_567), false, Ok(())));
    assert_eq!(d.description, "Riga uno\nRiga due");
    // Quello cifrato si salta.
    assert_eq!(d.streams.len(), 6);
    let (v, a) = d.pick(360);
    let v = v.unwrap();
    assert_eq!((v.itag, v.width, v.height, v.fps, v.size, v.init, v.index), (134, 640, 360, 25, 8_390_921, Some((0, 740)), Some((741, 1228))));
    assert_eq!(v.piece(0, 1228), "https://rr1.example/videoplayback?id=1&itag=134&range=0-1228");
    assert_eq!(a.unwrap().itag, 140);
    assert_eq!(d.pick(200).0.unwrap().itag, 160);
    assert_eq!(d.pick(100).0, None);
    let no = watch::parse_details(r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Accedi"},"videoDetails":{"videoId":"B"}}"#).unwrap();
    assert_eq!((no.playable, no.streams.len()), (Err("Accedi".into()), 0));
    assert!(watch::player_body("A\"", 1).contains(r#""clientName":"ANDROID""#) && watch::player_body("A\"", 1).contains(r#""videoId":"A\"""#));
}

#[test]
fn playlist_mista() {
    let v = |id: &str, ch: &str, when: i64| Video { id: id.into(), channel_id: ch.into(), when: Some(when), ..Video::default() };
    // Il canale A pubblica tanto: non più di 2 dei suoi.
    let a = alloc::vec![v("a1", "A", 100), v("a2", "A", 90), v("a3", "A", 80), v("a4", "A", 70)];
    let b = alloc::vec![v("b1", "B", 50), v("b2", "B", 85)];
    let c = alloc::vec![v("c1", "C", 95), v("a1", "C", 100)];
    let m = watch::mix(alloc::vec![a, b, c], 2);
    assert_eq!(m.iter().map(|v| v.id.as_str()).collect::<alloc::vec::Vec<_>>(), ["a1", "c1", "a2", "b2", "b1"]);
    assert_eq!(watch::ago(10_000, 10_000 - 7200, false), "2 ore fa");
    assert_eq!(watch::ago(10_000_000, 10_000_000 - 86_400, true), "1 day ago");
    assert_eq!(watch::ago(5, 9, false), "1 minuto fa");
}
