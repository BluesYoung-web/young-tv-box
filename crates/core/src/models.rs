//! TVBox spider response models and lenient JSON parsers for home, category,
//! detail, search and player responses.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Category {
    pub type_id: String,
    pub type_name: String,
    #[serde(default)]
    pub type_flag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct VideoItem {
    pub vod_id: String,
    pub vod_name: String,
    pub vod_pic: String,
    pub vod_remarks: String,
    #[serde(default)]
    pub type_name: String,
    #[serde(default)]
    pub vod_year: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Home {
    #[serde(default)]
    pub class: Vec<Category>,
    #[serde(default)]
    pub list: Vec<VideoItem>,
    #[serde(default)]
    pub filters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CategoryPage {
    pub page: i64,
    pub pagecount: i64,
    pub limit: i64,
    pub total: i64,
    pub list: Vec<VideoItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct VideoDetail {
    pub vod_id: String,
    pub vod_name: String,
    pub vod_pic: String,
    pub vod_content: String,
    pub vod_play_from: String,
    pub vod_play_url: String,
    pub vod_year: String,
    pub vod_area: String,
    pub vod_actor: String,
    pub vod_director: String,
    pub vod_remarks: String,
    pub type_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PlayerContent {
    pub url: String,
    #[serde(default)]
    pub parse: u32,
    #[serde(default)]
    pub play_url: String,
    #[serde(default)]
    pub header: BTreeMap<String, String>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub flag: String,
}

fn value_to_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn item_from_value(obj: &Value) -> VideoItem {
    let get = |keys: &[&str]| -> String {
        for key in keys {
            let s = value_to_string(obj.get(*key));
            if !s.is_empty() {
                return s;
            }
        }
        String::new()
    };
    VideoItem {
        vod_id: get(&["vod_id", "id", "vodId"]),
        vod_name: get(&["vod_name", "name", "vodName"]),
        vod_pic: get(&["vod_pic", "pic", "vodPic"]),
        vod_remarks: get(&["vod_remarks", "remarks", "note"]),
        type_name: get(&["type_name", "typeName"]),
        vod_year: get(&["vod_year", "year"]),
    }
}

fn list_from_array(value: Option<&Value>) -> Vec<VideoItem> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().map(item_from_value).collect())
        .unwrap_or_default()
}

pub fn parse_home(json: &str) -> Result<Home, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("home JSON: {e}"))?;
    if !value.is_object() {
        return Err("home response is not a JSON object".to_owned());
    }
    let class = value
        .get("class")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let type_id = value_to_string(item.get("type_id").or_else(|| item.get("id")));
                    if type_id.is_empty() {
                        return None;
                    }
                    Some(Category {
                        type_id,
                        type_name: value_to_string(
                            item.get("type_name").or_else(|| item.get("name")),
                        ),
                        type_flag: value_to_string(
                            item.get("type_flag").or_else(|| item.get("flag")),
                        ),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let list = list_from_array(value.get("list"));
    Ok(Home {
        class,
        list,
        filters: value.get("filters").cloned().unwrap_or(Value::Null),
    })
}

pub fn parse_category(json: &str) -> Result<CategoryPage, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("category JSON: {e}"))?;
    if !value.is_object() {
        return Err("category response is not a JSON object".to_owned());
    }
    let num = |key: &str| -> i64 {
        value
            .get(key)
            .and_then(|v| match v {
                Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
                Value::String(s) => s.parse().ok(),
                _ => None,
            })
            .unwrap_or(0)
    };
    let list = list_from_array(value.get("list"));
    let pagecount = {
        let pc = num("pagecount");
        if pc > 0 {
            pc
        } else {
            let total = num("total");
            let limit = num("limit");
            if total > 0 && limit > 0 {
                (total + limit - 1) / limit
            } else {
                1
            }
        }
    };
    Ok(CategoryPage {
        page: num("page").max(1),
        pagecount,
        limit: num("limit"),
        total: num("total"),
        list,
    })
}

pub fn parse_detail(json: &str) -> Result<VideoDetail, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("detail JSON: {e}"))?;
    let item = value
        .get("list")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| "detail response has no list[0]".to_owned())?;
    let get = |key: &str| value_to_string(item.get(key));
    Ok(VideoDetail {
        vod_id: get("vod_id"),
        vod_name: get("vod_name"),
        vod_pic: get("vod_pic"),
        vod_content: get("vod_content"),
        vod_play_from: get("vod_play_from"),
        vod_play_url: get("vod_play_url"),
        vod_year: get("vod_year"),
        vod_area: get("vod_area"),
        vod_actor: get("vod_actor"),
        vod_director: get("vod_director"),
        vod_remarks: get("vod_remarks"),
        type_name: get("type_name"),
    })
}

pub fn parse_search(json: &str) -> Result<Vec<VideoItem>, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("search JSON: {e}"))?;
    if !value.is_object() {
        return Err("search response is not a JSON object".to_owned());
    }
    Ok(list_from_array(value.get("list")))
}

pub fn parse_player(json: &str) -> Result<PlayerContent, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("player JSON: {e}"))?;
    if !value.is_object() {
        return Err("player response is not a JSON object".to_owned());
    }
    let mut header = BTreeMap::new();
    match value.get("header") {
        Some(Value::Object(obj)) => {
            for (k, v) in obj {
                let s = value_to_string(Some(v));
                if !s.is_empty() {
                    header.insert(k.clone(), s);
                }
            }
        }
        Some(Value::String(s)) if !s.trim().is_empty() => {
            if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(s) {
                for (k, v) in obj {
                    let s = value_to_string(Some(&v));
                    if !s.is_empty() {
                        header.insert(k, s);
                    }
                }
            }
        }
        _ => {}
    }
    let parse = match value.get("parse") {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        Some(Value::Bool(b)) => u32::from(*b),
        _ => 0,
    };
    Ok(PlayerContent {
        url: value_to_string(value.get("url")),
        parse,
        play_url: value_to_string(value.get("playUrl").or_else(|| value.get("play_url"))),
        header,
        format: value_to_string(value.get("format")),
        flag: value_to_string(value.get("flag")),
    })
}
