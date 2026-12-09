// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: lectura sin red de RSS, Atom de YouTube y resultados de Apple.

use roxmltree::{Document, Node};
use sustain_domain::{PodcastEpisode, PodcastFeed};
use url::Url;

fn text(node: Node<'_, '_>, name: &str) -> String {
    node.children()
        .find(|child| child.tag_name().name() == name)
        .and_then(|child| child.text())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

// Sustain300e: resumen legible, acotado y sin etiquetas HTML procedentes del feed.
fn plain_description(value: &str) -> String {
    let mut in_tag = false;
    let mut tag = String::new();
    let mut plain = String::new();
    for ch in value.chars().take(20_000) {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let tag = tag.trim().to_ascii_lowercase();
                plain.push(
                    if tag.starts_with("br") || ["/p", "/div", "/li"].contains(&tag.as_str()) {
                        '\n'
                    } else {
                        ' '
                    },
                );
            }
            _ if in_tag => tag.push(ch),
            _ => plain.push(ch),
        }
    }
    sustain_domain::clean_podcast_description(&plain)
        .chars()
        .take(2000)
        .collect()
}

pub fn duration_seconds(value: &str) -> Option<u64> {
    let parts = value.trim().split(':').collect::<Vec<_>>();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    parts.into_iter().try_fold(0_u64, |total, part| {
        total
            .checked_mul(60)?
            .checked_add(part.parse::<u64>().ok()?)
    })
}

/// Sustain300e: extrae una URL HTTP(S) de `<itunes:image href="..."/>` o `<image><url>...</url></image>`.
fn image_url(node: Node<'_, '_>) -> Option<String> {
    node.children().find_map(|child| {
        if child.tag_name().name() != "image" {
            return None;
        }
        let candidate = child.attribute("href").map(str::to_owned).or_else(|| {
            let url = text(child, "url");
            (!url.is_empty()).then_some(url)
        })?;
        http_url(&candidate).ok().map(String::from)
    })
}

/// Los límites impiden que un feed externo monopolice memoria o la interfaz.
pub fn parse_feed(xml: &str) -> Result<PodcastFeed, String> {
    if xml.len() > 8 * 1024 * 1024 {
        return Err("Feed exceeds 8 MiB".into());
    }
    let document = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = document.root_element();
    let youtube = root.tag_name().name() == "feed";
    let channel = if youtube {
        root
    } else {
        root.children()
            .find(|node| node.has_tag_name("channel"))
            .ok_or("Missing RSS channel")?
    };
    let artwork_url = image_url(channel);
    let mut episodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in channel
        .children()
        .filter(|node| node.has_tag_name(if youtube { "entry" } else { "item" }))
        .take(10_000)
    {
        let media_url = if youtube {
            item.children()
                .find(|node| {
                    node.has_tag_name("link")
                        && node.attribute("rel").is_none_or(|rel| rel == "alternate")
                })
                .and_then(|node| node.attribute("href"))
                .unwrap_or_default()
                .to_owned()
        } else {
            item.children()
                .find(|node| node.has_tag_name("enclosure"))
                .and_then(|node| node.attribute("url"))
                .unwrap_or_default()
                .to_owned()
        };
        if http_url(&media_url).is_err() {
            continue;
        }
        let mut guid = text(item, if youtube { "id" } else { "guid" });
        if guid.is_empty() {
            guid.clone_from(&media_url);
        }
        if !seen.insert(guid.clone()) {
            continue;
        }
        episodes.push(PodcastEpisode {
            checked: true,
            explicit: match text(item, "explicit").to_ascii_lowercase().as_str() {
                "yes" | "true" | "explicit" => Some(true),
                "no" | "false" | "clean" => Some(false),
                _ => match text(channel, "explicit").as_str() {
                    "yes" | "true" => Some(true),
                    "no" | "false" => Some(false),
                    _ => None,
                },
            },
            downloaded_bytes: 0,
            description: plain_description(&{
                let description = [
                    text(item, "description"),
                    text(item, "summary"),
                    text(item, "encoded"),
                ]
                .into_iter()
                .find(|value| !value.is_empty());
                description.unwrap_or_else(|| {
                    item.descendants()
                        .find(|node| node.tag_name().name() == "description")
                        .and_then(|node| node.text())
                        .unwrap_or_default()
                        .to_owned()
                })
            }),
            id: 0,
            guid,
            title: text(item, "title"),
            media_url,
            published: text(item, if youtube { "published" } else { "pubDate" }),
            duration_seconds: duration_seconds(&text(item, "duration")).unwrap_or(0),
            position_seconds: 0,
            listened: false,
            downloaded_path: None,
            artwork_url: image_url(item),
            artwork_path: None,
        });
    }
    // Sustain300e: algunos programas publican del antiguo al nuevo.
    episodes.sort_by_cached_key(|episode| {
        std::cmp::Reverse(
            chrono::DateTime::parse_from_rfc2822(&episode.published)
                .or_else(|_| chrono::DateTime::parse_from_rfc3339(&episode.published))
                .map(|date| date.timestamp())
                .ok(),
        )
    });
    Ok(PodcastFeed {
        author: channel
            .children()
            .find(|n| n.tag_name().name() == "author")
            .map(|n| {
                let name = text(n, "name");
                if name.is_empty() {
                    n.text().unwrap_or_default().trim().to_owned()
                } else {
                    name
                }
            })
            .unwrap_or_default(),
        description: plain_description(&text(channel, "description")),
        title: text(channel, "title"),
        artwork_url,
        youtube,
        episodes,
    })
}

fn http_url(input: &str) -> Result<Url, String> {
    let url = Url::parse(input).map_err(|error| error.to_string())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Expected an HTTP URL without credentials".into());
    }
    Ok(url)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubscriptionSource {
    Feed(String),
    AppleLookup(String),
    YoutubeChannel(String),
    Search(String),
}

pub fn subscription_source(input: &str) -> Result<SubscriptionSource, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Empty subscription".into());
    }
    if let Some(handle) = input.strip_prefix('@') {
        if handle.is_empty() || handle.contains(['/', '?', '#', ' ']) {
            return Err("Invalid YouTube handle".into());
        }
        return Ok(SubscriptionSource::YoutubeChannel(format!(
            "https://www.youtube.com/@{handle}"
        )));
    }
    if !input.contains("://") {
        return Ok(SubscriptionSource::Search(input.to_owned()));
    }
    let mut url = http_url(input)?;
    let host = url.host_str().unwrap_or_default();
    if matches!(host, "podcasts.apple.com" | "itunes.apple.com") {
        let id = url
            .path_segments()
            .into_iter()
            .flatten()
            .filter_map(|part| part.strip_prefix("id"))
            .find(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
            .ok_or("Missing Apple podcast id")?;
        return Ok(SubscriptionSource::AppleLookup(format!(
            "https://itunes.apple.com/lookup?id={id}"
        )));
    }
    if matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com") {
        if url.path() == "/feeds/videos.xml" {
            return Ok(SubscriptionSource::Feed(url.into()));
        }
        let playlist = url
            .query_pairs()
            .find(|(key, _)| key == "list")
            .map(|(_, value)| value.into_owned());
        let channel = url
            .path()
            .strip_prefix("/channel/")
            .map(|id| id.trim_end_matches('/').to_owned());
        if let Some((key, id)) = playlist
            .map(|id| ("playlist_id", id))
            .or_else(|| channel.map(|id| ("channel_id", id)))
        {
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return Err("Invalid YouTube id".into());
            }
            let mut feed = Url::parse("https://www.youtube.com/feeds/videos.xml")
                .map_err(|error| error.to_string())?;
            feed.query_pairs_mut().append_pair(key, &id);
            return Ok(SubscriptionSource::Feed(feed.into()));
        }
        url.set_query(None);
        url.set_fragment(None);
        return Ok(SubscriptionSource::YoutubeChannel(url.into()));
    }
    Ok(SubscriptionSource::Feed(url.into()))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodcastSearchResult {
    pub author: String,
    pub youtube: bool,
    pub artwork_path: Option<std::path::PathBuf>,
    pub title: String,
    pub feed_url: String,
    pub artwork_url: Option<String>,
}

pub fn parse_apple_results(json: &str) -> Result<Vec<PodcastSearchResult>, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let results = value
        .get("results")
        .and_then(serde_json::Value::as_array)
        .ok_or("Missing Apple results")?;
    Ok(results
        .iter()
        .filter_map(|item| {
            let feed_url = item.get("feedUrl")?.as_str()?;
            http_url(feed_url).ok()?;
            Some(PodcastSearchResult {
                author: item
                    .get("artistName")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .into(),
                youtube: false,
                artwork_path: None,
                title: item
                    .get("collectionName")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(feed_url)
                    .to_owned(),
                feed_url: feed_url.to_owned(),
                artwork_url: item
                    .get("artworkUrl600")
                    .or_else(|| item.get("artworkUrl100"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect())
}

pub fn apple_search_url(term: &str) -> String {
    // Sustain300e: construir la consulta evita interpretar el nombre como parámetros.
    let mut url = Url::parse("https://itunes.apple.com/search").expect("URL constante válida");
    url.query_pairs_mut()
        .append_pair("media", "podcast")
        .append_pair("country", "MX")
        .append_pair("term", term);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn podcast_advertising_with_inline_html_is_removed() {
        assert_eq!(
            plain_description(
                "<p>Contenido útil.</p><p>Hosted by <a href='https://example.org'>Simplecast</a>, an AdsWizz company. See https://pcm.adswizz.com/policy</p><p>Enlaces del episodio.</p>"
            ),
            "Contenido útil. Enlaces del episodio."
        );
    }

    #[test]
    fn rss_oldest_first_is_sorted_by_publication_date() {
        let feed = parse_feed(r#"<rss><channel><title>Test</title><item><guid>old</guid><pubDate>Thu, 26 Nov 2026 12:00:00 GMT</pubDate><enclosure url="https://example.org/old.mp3"/></item><item><guid>new</guid><pubDate>Fri, 27 Nov 2026 12:00:00 GMT</pubDate><enclosure url="https://example.org/new.mp3"/></item></channel></rss>"#).expect("feed local");
        assert_eq!(feed.episodes[0].guid, "new");
    }

    #[test]
    fn rss_namespaces_entities_duplicates_and_missing_guids() {
        let feed = parse_feed(r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>A &amp; B</title><itunes:author>Autor</itunes:author><description><![CDATA[<p>Descripción breve</p>]]></description><itunes:image href="https://example.org/cover.jpg"/><item><title>Uno</title><description><![CDATA[<p>Resumen del episodio</p>]]></description><itunes:explicit>yes</itunes:explicit><itunes:image href="https://example.org/ep1.jpg"/><guid>one</guid><enclosure url="https://example.org/one.mp3"/><itunes:duration>1:02:03</itunes:duration></item><item><guid>one</guid><enclosure url="https://example.org/one.mp3"/></item><item><itunes:image href="file:///etc/passwd"/><enclosure url="https://example.org/two.mp3"/></item><item><enclosure url="file:///etc/passwd"/></item></channel></rss>"#).expect("RSS");
        assert_eq!(feed.title, "A & B");
        assert_eq!(feed.author, "Autor");
        assert_eq!(feed.description, "Descripción breve");
        assert_eq!(
            feed.artwork_url.as_deref(),
            Some("https://example.org/cover.jpg")
        );
        assert_eq!(feed.episodes.len(), 2);
        assert_eq!(feed.episodes[0].duration_seconds, 3723);
        assert_eq!(feed.episodes[0].description, "Resumen del episodio");
        assert_eq!(feed.episodes[0].explicit, Some(true));
        assert_eq!(
            feed.episodes[0].artwork_url.as_deref(),
            Some("https://example.org/ep1.jpg")
        );
        assert_eq!(feed.episodes[1].guid, "https://example.org/two.mp3");
        assert_eq!(feed.episodes[1].artwork_url, None);
    }

    #[test]
    fn youtube_atom_and_source_resolution() {
        let feed = parse_feed(r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Canal</title><entry><group><description>Resumen de YouTube</description></group><id>yt:video:abc</id><title>Audio</title><link rel="alternate" href="https://www.youtube.com/watch?v=abc"/><published>2026-11-27T00:00:00Z</published></entry></feed>"#).expect("Atom");
        assert!(feed.youtube);
        assert_eq!(feed.episodes[0].description, "Resumen de YouTube");
        assert_eq!(feed.episodes[0].guid, "yt:video:abc");
        assert_eq!(
            subscription_source("https://youtube.com/playlist?list=PL_example").expect("lista"),
            SubscriptionSource::Feed(
                "https://www.youtube.com/feeds/videos.xml?playlist_id=PL_example".into()
            )
        );
        assert!(matches!(
            subscription_source("https://youtube.com/@example").expect("canal"),
            SubscriptionSource::YoutubeChannel(_)
        ));
        assert!(matches!(
            subscription_source("@example").expect("usuario"),
            SubscriptionSource::YoutubeChannel(_)
        ));
        assert!(subscription_source("file:///tmp/feed").is_err());
    }

    #[test]
    fn apple_lookup_and_search_are_podcast_specific() {
        assert_eq!(
            subscription_source("https://podcasts.apple.com/mx/podcast/example/id1234")
                .expect("Apple"),
            SubscriptionSource::AppleLookup("https://itunes.apple.com/lookup?id=1234".into())
        );
        let results = parse_apple_results(r#"{"results":[{"collectionName":"Programa","feedUrl":"https://example.org/rss"},{"feedUrl":"file:///tmp/rss"}]}"#).expect("resultados");
        assert_eq!(results.len(), 1);
        assert!(apple_search_url("A & B").contains("term=A+%26+B"));
        assert!(parse_feed("<rss>").is_err());
    }
}
