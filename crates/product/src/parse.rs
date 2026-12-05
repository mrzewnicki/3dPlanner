//! HTML / JSON-LD / Open Graph extraction (no network).

use crate::types::{ExtractionSource, ProductInfo};
use furniture::FurnitureCategory;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

fn re_ld_json() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?is)<script[^>]*type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#,
        )
        .expect("ld+json regex")
    })
}

fn re_meta() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)<meta\s+[^>]*(?:property|name)\s*=\s*["']([^"']+)["'][^>]*content\s*=\s*["']([^"']*)["'][^>]*/?>|<meta\s+[^>]*content\s*=\s*["']([^"']*)["'][^>]*(?:property|name)\s*=\s*["']([^"']+)["'][^>]*/?>"#,
        )
        .expect("meta regex")
    })
}

fn re_title() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("title regex"))
}

fn re_dims() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(\d+(?:[.,]\d+)?)\s*(cm|mm|m|in|inch|inches)?\s*[xX\x{00d7}]\s*(\d+(?:[.,]\d+)?)\s*(cm|mm|m|in|inch|inches)?\s*(?:[xX\x{00d7}]\s*(\d+(?:[.,]\d+)?)\s*(cm|mm|m|in|inch|inches)?)?"#,
        )
        .expect("dims regex")
    })
}

/// Parse HTML document into a [`ProductInfo`] seed (caller sets URL).
pub fn extract_from_html(html: &str, page_url: &str) -> ProductInfo {
    let mut info = ProductInfo::empty(page_url);
    extract_json_ld(html, &mut info);
    extract_open_graph(html, &mut info);
    extract_html_hints(html, &mut info);
    try_parse_dimensions(&mut info);
    infer_category(&mut info);
    info.refresh_needs_manual();
    if info.needs_manual {
        info.warnings
            .push("Some fields missing — complete name/dimensions manually if needed".into());
    }
    info
}

fn extract_json_ld(html: &str, info: &mut ProductInfo) {
    for cap in re_ld_json().captures_iter(html) {
        let raw = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if raw.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        for node in flatten_ld_nodes(&value) {
            if apply_json_ld_product(&node, info) {
                if !info.sources.contains(&ExtractionSource::JsonLd) {
                    info.sources.push(ExtractionSource::JsonLd);
                }
            }
        }
    }
}

fn flatten_ld_nodes(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(arr) => arr.iter().flat_map(flatten_ld_nodes).collect(),
        Value::Object(map) => {
            if let Some(graph) = map.get("@graph") {
                return flatten_ld_nodes(graph);
            }
            vec![value.clone()]
        }
        _ => Vec::new(),
    }
}

fn type_is_product(t: &Value) -> bool {
    match t {
        Value::String(s) => {
            let s = s.to_ascii_lowercase();
            s.contains("product") || s.ends_with("/product")
        }
        Value::Array(arr) => arr.iter().any(type_is_product),
        _ => false,
    }
}

fn apply_json_ld_product(node: &Value, info: &mut ProductInfo) -> bool {
    let Some(obj) = node.as_object() else {
        return false;
    };
    let ty = obj.get("@type");
    if !ty.is_some_and(type_is_product) {
        // Still accept Offer-only pages if name present later via OG
        if !obj.contains_key("name") || !obj.contains_key("image") {
            return false;
        }
    }

    if info.name.is_none() {
        if let Some(n) = obj.get("name").and_then(|v| json_string(v)) {
            info.name = Some(n);
        }
    }
    if info.description.is_none() {
        if let Some(d) = obj.get("description").and_then(|v| json_string(v)) {
            info.description = Some(d);
        }
    }
    if info.brand.is_none() {
        info.brand = brand_from_json(obj.get("brand"));
    }
    for img in images_from_json(obj.get("image")) {
        push_unique(&mut info.image_urls, img);
    }
    if info.materials_text.is_none() {
        if let Some(m) = obj.get("material").and_then(|v| json_string(v)) {
            info.materials_text = Some(m);
        }
    }
    if let Some(cat) = obj.get("category").and_then(|v| json_string(v)) {
        info.category_hint = Some(cat);
    }
    // schema.org width/height/depth as QuantitativeValue or text
    absorb_size_field(obj.get("width"), &mut info.width_m, &mut info.dimension_raw);
    absorb_size_field(
        obj.get("height"),
        &mut info.height_m,
        &mut info.dimension_raw,
    );
    absorb_size_field(obj.get("depth"), &mut info.depth_m, &mut info.dimension_raw);
    if let Some(add) = obj.get("additionalProperty") {
        scan_additional_property(add, info);
    }
    true
}

fn brand_from_json(v: Option<&Value>) -> Option<String> {
    let v = v?;
    if let Some(s) = json_string(v) {
        return Some(s);
    }
    v.as_object()
        .and_then(|o| o.get("name"))
        .and_then(|n| json_string(n))
}

fn images_from_json(v: Option<&Value>) -> Vec<String> {
    let Some(v) = v else {
        return Vec::new();
    };
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(arr) => arr
            .iter()
            .filter_map(|x| {
                json_string(x).or_else(|| {
                    x.as_object()
                        .and_then(|o| o.get("url").or_else(|| o.get("contentUrl")))
                        .and_then(json_string)
                })
            })
            .collect(),
        Value::Object(o) => o
            .get("url")
            .or_else(|| o.get("contentUrl"))
            .and_then(json_string)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn absorb_size_field(v: Option<&Value>, slot: &mut Option<f32>, raw: &mut Vec<String>) {
    let Some(v) = v else {
        return;
    };
    if let Some(s) = json_string(v) {
        raw.push(s.clone());
        if slot.is_none() {
            *slot = parse_single_measure(&s);
        }
        return;
    }
    if let Some(obj) = v.as_object() {
        if let Some(val) = obj.get("value").and_then(|x| {
            x.as_f64()
                .map(|f| f as f32)
                .or_else(|| json_string(x).and_then(|s| s.replace(',', ".").parse().ok()))
        }) {
            let unit = obj
                .get("unitCode")
                .or_else(|| obj.get("unitText"))
                .and_then(json_string)
                .unwrap_or_else(|| "cm".into());
            raw.push(format!("{val} {unit}"));
            if slot.is_none() {
                *slot = Some(to_meters(val, &unit));
            }
        }
    }
}

fn scan_additional_property(v: &Value, info: &mut ProductInfo) {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj
            .get("name")
            .or_else(|| obj.get("propertyID"))
            .and_then(json_string)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let value = obj.get("value").and_then(json_string).unwrap_or_default();
        if value.is_empty() {
            continue;
        }
        info.dimension_raw.push(format!("{name}: {value}"));
        if name.contains("width") && info.width_m.is_none() {
            info.width_m = parse_single_measure(&value);
        } else if name.contains("height") && info.height_m.is_none() {
            info.height_m = parse_single_measure(&value);
        } else if (name.contains("depth") || name.contains("length")) && info.depth_m.is_none() {
            info.depth_m = parse_single_measure(&value);
        }
    }
}

fn extract_open_graph(html: &str, info: &mut ProductInfo) {
    let mut og_title = None;
    let mut og_desc = None;
    let mut og_image = None;
    let mut og_brand = None;

    for cap in re_meta().captures_iter(html) {
        let (key, val) = if let (Some(k), Some(v)) = (cap.get(1), cap.get(2)) {
            (k.as_str(), v.as_str())
        } else if let (Some(v), Some(k)) = (cap.get(3), cap.get(4)) {
            (k.as_str(), v.as_str())
        } else {
            continue;
        };
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "og:title" | "twitter:title" => {
                if og_title.is_none() {
                    og_title = Some(val.to_string());
                }
            }
            "og:description" | "description" | "twitter:description" => {
                if og_desc.is_none() {
                    og_desc = Some(val.to_string());
                }
            }
            "og:image" | "twitter:image" => {
                if og_image.is_none() {
                    og_image = Some(val.to_string());
                }
            }
            "og:brand" | "product:brand" | "brand" => {
                if og_brand.is_none() {
                    og_brand = Some(val.to_string());
                }
            }
            "product:material" => {
                if info.materials_text.is_none() {
                    info.materials_text = Some(val.to_string());
                }
            }
            _ => {}
        }
    }

    let mut used = false;
    if info.name.is_none() {
        if let Some(t) = og_title {
            info.name = Some(t);
            used = true;
        }
    }
    if info.description.is_none() {
        if let Some(d) = og_desc {
            info.description = Some(d);
            used = true;
        }
    }
    if let Some(img) = og_image {
        push_unique(&mut info.image_urls, img);
        used = true;
    }
    if info.brand.is_none() {
        if let Some(b) = og_brand {
            info.brand = Some(b);
            used = true;
        }
    }
    if used && !info.sources.contains(&ExtractionSource::OpenGraph) {
        info.sources.push(ExtractionSource::OpenGraph);
    }
}

fn extract_html_hints(html: &str, info: &mut ProductInfo) {
    let mut used = false;
    if info.name.is_none() {
        if let Some(cap) = re_title().captures(html) {
            let title = strip_tags(cap.get(1).map(|m| m.as_str()).unwrap_or(""))
                .trim()
                .to_string();
            if !title.is_empty() {
                info.name = Some(title);
                used = true;
            }
        }
    }
    // Collect a few dimension-looking strings from visible text-ish content
    for cap in re_dims().captures_iter(html) {
        let s = cap.get(0).map(|m| m.as_str()).unwrap_or("").trim();
        if s.len() < 40 {
            info.dimension_raw.push(s.to_string());
            used = true;
        }
        if info.dimension_raw.len() > 8 {
            break;
        }
    }
    if used && !info.sources.contains(&ExtractionSource::HtmlHints) {
        info.sources.push(ExtractionSource::HtmlHints);
    }
}

fn try_parse_dimensions(info: &mut ProductInfo) {
    if info.width_m.is_some() && info.height_m.is_some() && info.depth_m.is_some() {
        return;
    }
    for raw in info.dimension_raw.clone() {
        if let Some((w, h, d)) = parse_triple_measure(&raw) {
            info.width_m = info.width_m.or(Some(w));
            info.height_m = info.height_m.or(Some(h));
            info.depth_m = info.depth_m.or(Some(d));
            break;
        }
    }
}

pub fn parse_triple_measure(s: &str) -> Option<(f32, f32, f32)> {
    let cap = re_dims().captures(s)?;
    let a: f32 = cap.get(1)?.as_str().replace(',', ".").parse().ok()?;
    let u1 = cap.get(2).map(|m| m.as_str()).unwrap_or("");
    let b: f32 = cap.get(3)?.as_str().replace(',', ".").parse().ok()?;
    let u2 = cap.get(4).map(|m| m.as_str()).unwrap_or(u1);
    let (c, u3) = if let Some(m) = cap.get(5) {
        let c: f32 = m.as_str().replace(',', ".").parse().ok()?;
        let u3 = cap.get(6).map(|x| x.as_str()).unwrap_or(u2);
        (c, u3)
    } else {
        // two numbers → assume W x D, default height
        return Some((
            to_meters(a, if u1.is_empty() { "cm" } else { u1 }),
            0.8,
            to_meters(b, if u2.is_empty() { "cm" } else { u2 }),
        ));
    };
    // Prefer W x H x D ordering when three present
    Some((
        to_meters(a, if u1.is_empty() { u3 } else { u1 }),
        to_meters(b, if u2.is_empty() { u3 } else { u2 }),
        to_meters(c, u3),
    ))
}

pub fn parse_single_measure(s: &str) -> Option<f32> {
    let re = Regex::new(r#"(?i)(\d+(?:[.,]\d+)?)\s*(cm|mm|m|in|inch|inches)?"#).ok()?;
    let cap = re.captures(s)?;
    let v: f32 = cap.get(1)?.as_str().replace(',', ".").parse().ok()?;
    let unit = cap.get(2).map(|m| m.as_str()).unwrap_or("cm");
    Some(to_meters(v, unit))
}

pub fn to_meters(value: f32, unit: &str) -> f32 {
    let u = unit.trim().trim_matches('"').to_ascii_lowercase();
    match u.as_str() {
        "m" | "meter" | "meters" | "metre" | "metres" | "mtr" => value,
        "mm" => value / 1000.0,
        "in" | "inch" | "inches" => value * 0.0254,
        "cmt" | "cm" | "" => value / 100.0,
        _ => value / 100.0, // default cm
    }
}

fn infer_category(info: &mut ProductInfo) {
    if info.category.is_some() {
        return;
    }
    let blob = format!(
        "{} {} {}",
        info.name.as_deref().unwrap_or(""),
        info.description.as_deref().unwrap_or(""),
        info.category_hint.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    info.category = Some(category_from_text(&blob));
}

pub fn category_from_text(blob: &str) -> FurnitureCategory {
    if blob.contains("bathtub")
        || blob.contains("shower")
        || blob.contains("toilet")
        || blob.contains("vanity")
        || blob.contains("washing machine")
        || blob.contains("washer")
        || blob.contains("bathroom")
    {
        FurnitureCategory::Bathroom
    } else if blob.contains("fridge")
        || blob.contains("refrigerator")
        || blob.contains("stove")
        || blob.contains("oven")
        || blob.contains("cooktop")
        || blob.contains("kitchen")
        || blob.contains("sink")
        || blob.contains("countertop")
    {
        FurnitureCategory::Kitchen
    } else if blob.contains("sofa")
        || blob.contains("armchair")
        || blob.contains("chair")
        || blob.contains("seat")
    {
        FurnitureCategory::Seating
    } else if blob.contains("bed") || blob.contains("mattress") {
        FurnitureCategory::Sleeping
    } else if blob.contains("desk") {
        FurnitureCategory::Desk
    } else if blob.contains("table") {
        FurnitureCategory::Table
    } else if blob.contains("wardrobe")
        || blob.contains("cabinet")
        || blob.contains("shelf")
        || blob.contains("storage")
    {
        FurnitureCategory::Storage
    } else if blob.contains("tv") || blob.contains("media") {
        FurnitureCategory::Media
    } else {
        FurnitureCategory::Storage
    }
}

fn json_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.is_empty() && !list.iter().any(|x| x == &item) {
        list.push(item);
    }
}

fn strip_tags(s: &str) -> String {
    let re = Regex::new(r"<[^>]+>").ok();
    match re {
        Some(r) => r.replace_all(s, "").to_string(),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_JSON_LD: &str = r#"
<!DOCTYPE html><html><head>
<title>Shop</title>
<script type="application/ld+json">
{
  "@context":"https://schema.org/",
  "@type":"Product",
  "name":"Nordic Sofa",
  "description":"A comfy 3-seat sofa",
  "brand":{"@type":"Brand","name":"Acme Home"},
  "image":["https://cdn.example.com/sofa.jpg"],
  "material":"fabric",
  "category":"Sofa",
  "width":{"@type":"QuantitativeValue","value":220,"unitCode":"CMT"},
  "height":{"@type":"QuantitativeValue","value":85,"unitText":"cm"},
  "depth":{"@type":"QuantitativeValue","value":90,"unitText":"cm"}
}
</script>
</head><body></body></html>
"#;

    const FIXTURE_OG: &str = r#"
<html><head>
<meta property="og:title" content="Oak Desk 120x60"/>
<meta property="og:description" content="Solid oak writing desk"/>
<meta property="og:image" content="https://cdn.example.com/desk.png"/>
<meta property="og:brand" content="OakCo"/>
<meta name="description" content="fallback"/>
</head><body><p>Size: 120 x 75 x 60 cm</p></body></html>
"#;

    #[test]
    fn parses_json_ld_product() {
        let info = extract_from_html(FIXTURE_JSON_LD, "https://shop.example/sofa");
        assert_eq!(info.name.as_deref(), Some("Nordic Sofa"));
        assert_eq!(info.brand.as_deref(), Some("Acme Home"));
        assert!(info.sources.contains(&ExtractionSource::JsonLd));
        assert!((info.width_m.unwrap() - 2.2).abs() < 1e-3);
        assert!((info.height_m.unwrap() - 0.85).abs() < 1e-3);
        assert!((info.depth_m.unwrap() - 0.9).abs() < 1e-3);
        assert_eq!(info.category, Some(FurnitureCategory::Seating));
        assert!(!info.needs_manual);
    }

    #[test]
    fn parses_open_graph_and_body_dims() {
        let info = extract_from_html(FIXTURE_OG, "https://shop.example/desk");
        assert_eq!(info.name.as_deref(), Some("Oak Desk 120x60"));
        assert!(info.sources.contains(&ExtractionSource::OpenGraph));
        assert!(info.image_urls.iter().any(|u| u.contains("desk.png")));
        assert!(info.width_m.is_some());
    }
}
