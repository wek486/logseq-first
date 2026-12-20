use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

#[derive(Serialize)]
pub struct Catalog {
    title: String,
    pages: Vec<Part>,
    season: String,
    episodes: Vec<Episode>,
}
#[derive(Serialize)]
struct Episode {
    id: String,
    title: String,
    part: u32,
}
#[derive(Serialize)]
struct Part {
    part: u32,
    title: String,
    duration: u64,
}

fn parse(body: &Value) -> Result<Catalog, String> {
    if body["code"].as_i64() != Some(0) {
        return Err(body["message"]
            .as_str()
            .unwrap_or("目录请求失败")
            .to_string());
    }
    let data = &body["data"];
    let title = data["title"].as_str().unwrap_or_default().trim().to_owned();
    let rows = data["pages"]
        .as_array()
        .or_else(|| data.as_array())
        .filter(|a| !a.is_empty())
        .ok_or("未获取到分 P")?;
    let mut pages = Vec::new();
    for row in rows {
        let part = row["page"]
            .as_u64()
            .filter(|n| (1..=9999).contains(n))
            .ok_or("分 P 编号异常")? as u32;
        let name = row["part"].as_str().unwrap_or_default().trim();
        let name = if name.is_empty() {
            title.as_str()
        } else {
            name
        };
        pages.push(Part {
            part,
            title: if name.is_empty() {
                format!("P{part}")
            } else {
                name.chars().take(280).collect()
            },
            duration: row["duration"].as_u64().unwrap_or_default(),
        });
    }
    pages.sort_by_key(|p| p.part);
    if pages.windows(2).any(|pair| pair[0].part == pair[1].part) {
        return Err("分 P 编号重复".into());
    }
    let collection = &data["ugc_season"];
    let season = collection["title"].as_str().unwrap_or_default().to_owned();
    let mut episodes = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for section in collection["sections"].as_array().into_iter().flatten() {
        for row in section["episodes"].as_array().into_iter().flatten() {
            let Some(id) = row["bvid"].as_str().or_else(|| row["arc"]["bvid"].as_str()) else {
                continue;
            };
            if id.len() != 12
                || !id.starts_with("BV")
                || !id.bytes().all(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            let part = row["page"]["page"]
                .as_u64()
                .filter(|n| (1..=9999).contains(n))
                .unwrap_or(1) as u32;
            if !seen.insert((id, part)) {
                continue;
            }
            let name = row["title"]
                .as_str()
                .or_else(|| row["arc"]["title"].as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            episodes.push(Episode {
                id: id.into(),
                part,
                title: name.chars().take(280).collect(),
            });
        }
    }
    Ok(Catalog {
        title,
        pages,
        season,
        episodes,
    })
}

#[tauri::command]
pub async fn bilibili_catalog(id: String) -> Result<Catalog, String> {
    let param = if id.len() == 12
        && id.starts_with("BV")
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        format!("bvid={id}")
    } else if let Some(aid) = id
        .strip_prefix("av")
        .filter(|a| !a.is_empty() && a.len() <= 12 && a.bytes().all(|b| b.is_ascii_digit()))
    {
        format!("aid={aid}")
    } else {
        return Err("视频编号无效".into());
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("LogseqFirst/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let mut error = String::new();
    for endpoint in ["web-interface/view", "player/pagelist"] {
        let result = async {
            let mut response = client
                .get(format!("https://api.bilibili.com/x/{endpoint}?{param}"))
                .header("Referer", "https://www.bilibili.com/")
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                if bytes.len() + chunk.len() > 8_000_000 {
                    return Err("目录数据过大".into());
                }
                bytes.extend_from_slice(&chunk);
            }
            parse(&serde_json::from_slice(&bytes).map_err(|_| "目录响应无效")?)
        }
        .await;
        match result {
            Ok(c) => return Ok(c),
            Err(e) => error = e,
        }
    }
    Err(format!("无法读取 B 站目录（{error}），可手动填写结束 P"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn collection_preserves_section_order_and_skips_duplicates() {
        let episode = json!({"bvid":"BV1234567890","title":"one"});
        let c=parse(&json!({"code":0,"data":{"pages":[{"page":1}],"ugc_season":{"title":"course",
            "sections":[{"episodes":[episode.clone()]},{"episodes":[episode,{"bvid":"BV1234567891","title":"two"}]}]}}})).unwrap();
        assert_eq!(c.episodes.len(), 2);
        assert_eq!(c.episodes[1].title, "two");
    }
    #[test]
    fn catalog_formats() {
        let c=parse(&json!({"code":0,"data":{"title":"Rust","pages":[{"page":2,"part":"B"},{"page":1,"part":"A"}]}})).unwrap();
        assert_eq!(c.pages[0].title, "A");
        assert_eq!(
            parse(&json!({"code":0,"data":[{"page":1}]})).unwrap().pages[0].title,
            "P1"
        );
        assert!(parse(&json!({"code":-404})).is_err());
    }
    #[tokio::test]
    #[ignore = "requires public Bilibili API"]
    async fn public_catalog() {
        let result = bilibili_catalog("BV1uT4y1P7CX".into()).await.unwrap();
        assert!(result.pages.len() >= 2);
        println!("received {} parts", result.pages.len());
        let large = bilibili_catalog("BV1wD4y1o7AS".into()).await.unwrap();
        assert!(large.pages.len() > 100);
        println!("received {} parts for tutorial", large.pages.len());
    }
}
