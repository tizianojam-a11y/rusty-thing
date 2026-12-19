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

const NEXT: &str = r#"{"onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[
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
