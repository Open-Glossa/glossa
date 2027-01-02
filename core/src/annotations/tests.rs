use super::*;

const READER_APP: &str = include_str!("../../testdata/annotations/reader-app.annotation");
const FRAGMENT_CFI: &str = include_str!("../../testdata/annotations/fragment-cfi.annotation");

#[test]
fn a_file_passes_through_with_everything_it_had() {
    let set = parse_any(READER_APP).unwrap();
    let before: Json = serde_json::from_str(READER_APP).unwrap();
    assert_eq!(serde_json::to_value(set).unwrap(), before);
}

#[test]
fn other_apps_spellings_are_read() {
    let set = parse_any(FRAGMENT_CFI).unwrap();
    assert_eq!(set.about.identifier, ["urn:isbn:978-1-234-56789-7"]);
    assert_eq!(set.about.creator[0], "Anne O'Tater");
    assert_eq!(set.about.date, "1865");
    let p = read(&set.items[0]);
    let cfi = p.cfi.unwrap();
    assert_eq!((cfi.spine, p.page.as_str(), p.colour), (2, "12", "green"));
    assert_eq!(cfi.value(), "/4/2/2/1,:4,:18");
}

#[test]
fn export_keeps_what_it_does_not_know() {
    let set = parse_any(READER_APP).unwrap();
    let p = read(&set.items[0]);
    let a = to_annotation(&Mark {
        id: "h1".into(),
        annotation_id: p.id.clone(),
        created: p.created.unwrap(),
        colour: "green",
        look: "underline",
        note: p.note,
        tags: p.tags,
        quote: Quote {
            prefix: "the second chapter says ".into(),
            exact: "light is light".into(),
            suffix: " and nothing more".into(),
        },
        source: p.source,
        cfi: parse_cfi("/4/2/2,/1:4,/1:18").ok(),
        progression: Some(0.25),
        original: p.original,
        ..Mark::default()
    });
    let got = serde_json::to_value(a).unwrap();
    assert_eq!(got["id"], p.id.as_str());
    assert_eq!(got["x-reader-flag"], "keep me");
    assert_eq!(got["modified"], "2026-09-21T09:00:00Z");
    assert!(!got["creator"].is_null());
    assert_eq!(got["body"]["color"], "green");
    assert_eq!(got["body"]["highlight"], "underline");
    assert_eq!(got["body"]["value"], "A *clear* note");
    assert!(!got["body"]["x-reader-body"].is_null());
    let selectors = got["target"]["selector"].as_array().unwrap();
    for kind in [
        TEXT_QUOTE,
        CFI,
        PROGRESSION,
        "CssSelector",
        "x-reader:Region",
    ] {
        let n = selectors.iter().filter(|s| s["type"] == kind).count();
        assert_eq!(n, 1, "{kind}");
    }
    assert_eq!(got["target"]["meta"]["x-reader-meta"], "yes");
}

#[test]
fn ids_are_stable_and_look_like_uuids() {
    assert_eq!(new_id("01HX"), new_id("01HX"));
    assert_ne!(new_id("01HX"), new_id("01HY"));
    assert!(new_id("01HX").starts_with("urn:uuid:"));
    assert_eq!(new_id("01HX").len(), "urn:uuid:".len() + 36);
}

#[test]
fn a_cfi_range_round_trips() {
    for v in [
        "/4[body01]/10[para05],/2/1:1,/3:4",
        "/4/2/1,:3,:9",
        "/4/2,/2/1:0,/4/3:12",
    ] {
        let r = parse_cfi(v).unwrap();
        let again = parse_cfi(&r.value()).unwrap();
        assert_eq!((again.start, again.end), (r.start, r.end), "{v}");
    }
    let r = parse_cfi("/4/10,/2/1:1,/3:4").unwrap();
    assert_eq!(
        (r.start.steps.len(), r.start.steps[3].n, r.start.offset),
        (4, 1, 1)
    );
    assert_eq!((r.end.steps[2].n, r.end.offset), (3, 4));
    for bad in ["", "/4,/2", "/x", "/4/2,:1"] {
        assert!(parse_cfi(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn boxes() {
    let b = PageBox::fractions([0.125, 0.4, 0.3, 0.022]);
    assert_eq!(b.value(), "percent:12.5,40,30,2.2");
    let f = b.fractions_of(0.0, 0.0).unwrap();
    assert!(f[0] == 0.125 && (f[3] - 0.022).abs() < 1e-9);
    let points = parse_box("50,50,650,480").unwrap();
    let f = points.fractions_of(1000.0, 500.0).unwrap();
    assert_eq!(f[..3], [0.05, 0.1, 0.65]);
    assert!(points.fractions_of(0.0, 0.0).is_none());
    assert!(parse_box("1,2,3").is_none());
}

#[test]
fn colours_map_to_the_nearest_of_six() {
    for (from, want) in [
        ("Orange", "orange"),
        ("#ffd400", "yellow"),
        ("#2ea8e5", "blue"),
        ("#5fb236", "green"),
        ("#a28ae5", "purple"),
        ("#e56eee", "pink"),
        ("#f19837", "orange"),
        ("red", "orange"),
        ("nonsense", "yellow"),
        ("", "yellow"),
    ] {
        assert_eq!(nearest_colour(from), want, "{from:?}");
    }
    assert_eq!(split_style("orange"), ("orange", "solid"));
    assert_eq!(split_style("underline"), ("yellow", "underline"));
    assert_eq!(split_style("blue-strikethrough"), ("blue", "strikethrough"));
    assert_eq!(style_name("pink", "outline"), "pink-outline");
    assert_eq!(style_name("pink", "solid"), "pink");
}

#[test]
fn quotes_use_the_words_around_them() {
    let d = Doc::new(&[
        "First: the same words end one",
        "second: the same words end two",
        "A last line.",
    ]);
    let find = |prefix: &str, exact: &str, suffix: &str| {
        let q = Quote {
            prefix: prefix.into(),
            exact: exact.into(),
            suffix: suffix.into(),
        };
        let hits = d.find_all(&q);
        let scores: Vec<usize> = hits.iter().map(|h| h.score).collect();
        match choose(&scores) {
            Found::At(i) => Ok((hits[i].a, hits[i].b)),
            other => Err(other),
        }
    };
    let (a, b) = find("second: ", "the same words", " end two").unwrap();
    assert_eq!(d.slice(a, b), "the same words");
    assert_eq!(d.pos(a), (1, "second: ".len()));
    assert_eq!(find("", "the same words", ""), Err(Found::Ambiguous));
    assert_eq!(find("zzz", "the same words", "yyy"), Err(Found::Ambiguous));
    let (a, b) = find("", "A   last\nline.", "").unwrap();
    assert_eq!(d.slice(a, b), "A last line.");
    assert_eq!(find("", "not in the book", ""), Err(Found::No));
}

#[test]
fn a_quote_has_about_32_characters_either_side() {
    let text = "abcdefghij".repeat(10);
    let d = Doc::new(&[&text]);
    let q = d.quote_at(40, 45);
    assert_eq!(q.exact, text[40..45]);
    assert_eq!(q.prefix, text[8..40]);
    assert_eq!(q.suffix.len(), 32);
    let edge = d.quote_at(0, 3);
    assert_eq!((edge.prefix.as_str(), edge.exact.as_str()), ("", "abc"));
}

#[test]
fn positions_count_utf16_units() {
    let d = Doc::new(&["a😀b", "second"]);
    let i = d.index(0, 3).unwrap();
    assert_eq!(d.slice(i, i + 1), "b");
    assert_eq!(d.pos(i), (0, 3));
    assert!(d.index(5, 0).is_none());
}

#[test]
fn an_annotation_or_a_list_is_taken() {
    let one = r#"{"id":"urn:uuid:1","type":"Annotation","created":"2026-01-01T00:00:00Z",
        "target":{"source":"x"},"body":{"type":"TextualBody","value":"v"}}"#;
    assert_eq!(parse_any(one).unwrap().items.len(), 1);
    assert_eq!(parse_any(&format!("[{one},{one}]")).unwrap().items.len(), 2);
    assert!(parse_any(r#"{"type":"Something"}"#).is_err());
    assert!(parse_any("not json").is_err());
}

#[test]
fn a_new_set_carries_what_the_format_needs() {
    let now = parse_rfc3339("2026-12-04T01:02:03Z").unwrap();
    let about = About {
        title: "T".into(),
        ..About::default()
    };
    let got = serde_json::to_value(new_set(about, Vec::new(), "0.7.0", now)).unwrap();
    assert_eq!(got["type"], "AnnotationSet");
    assert_eq!(got["@context"], CONTEXT);
    assert_eq!(got["generated"], "2026-12-04T01:02:03Z");
    assert!(got["items"].is_array());
    assert_eq!(got["generator"]["type"], "Software");
}

#[test]
fn times_are_read_with_offsets_and_fractions() {
    let t = |s| parse_rfc3339(s);
    assert_eq!(t("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(t("1970-01-01T01:00:00.5+01:00"), Some(500));
    assert_eq!(t("2026-02-30T00:00:00Z"), None);
    assert_eq!(t("yesterday"), None);
    assert_eq!(
        stamp(t("2000-02-29T23:59:59Z").unwrap()),
        "2000-02-29T23:59:59Z"
    );
}
