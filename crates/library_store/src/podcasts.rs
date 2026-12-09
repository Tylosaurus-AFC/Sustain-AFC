// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: los episodios no son canciones y nunca entran en listas musicales.

use crate::{SqliteLibraryStore, StoreResult};
use rusqlite::params;
use sustain_domain::{PodcastEpisode, PodcastFeed};

pub(crate) const SCHEMA_SQL: &str = "
CREATE TABLE podcast_subscriptions (
 id INTEGER PRIMARY KEY, feed_url TEXT NOT NULL UNIQUE, title TEXT NOT NULL,
 artwork_url TEXT, youtube INTEGER NOT NULL DEFAULT 0,
 auto_download INTEGER NOT NULL DEFAULT 3 CHECK(auto_download IN (0,1,3,5,-1)),
 delete_after_days INTEGER CHECK(delete_after_days > 0), last_checked INTEGER
);
CREATE TABLE podcast_episodes (
 id INTEGER PRIMARY KEY, subscription_id INTEGER NOT NULL REFERENCES podcast_subscriptions(id) ON DELETE CASCADE,
 guid TEXT NOT NULL, title TEXT NOT NULL, media_url TEXT NOT NULL, published TEXT NOT NULL,
 duration_seconds INTEGER NOT NULL DEFAULT 0 CHECK(duration_seconds >= 0),
 position_seconds INTEGER NOT NULL DEFAULT 0 CHECK(position_seconds >= 0),
 listened INTEGER NOT NULL DEFAULT 0, listened_at INTEGER, downloaded_path TEXT, downloaded_root TEXT,
 feed_order INTEGER NOT NULL, UNIQUE(subscription_id,guid)
);
CREATE INDEX podcast_episode_subscription ON podcast_episodes(subscription_id,feed_order);
CREATE TABLE podcast_device_policy (device_id TEXT PRIMARY KEY, mode INTEGER NOT NULL CHECK(mode IN (0,-1,1,3,5)));
";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodcastSubscription {
    pub last_checked: Option<i64>,
    pub keep_limit: i32,
    pub oldest_first: bool,
    pub artwork_path: Option<std::path::PathBuf>,
    pub id: i64,
    pub feed_url: String,
    pub feed: PodcastFeed,
    /// -1: todos; 0: manual; 1, 3 o 5: últimos episodios.
    pub auto_download: i32,
    pub delete_after_days: Option<u32>,
}

pub enum PodcastStoreCommand {
    Checked {
        id: i64,
        guid: Option<String>,
        checked: bool,
    },
    Configure {
        id: i64,
        latest: i32,
        delete_days: Option<u32>,
        oldest_first: bool,
        keep_limit: i32,
    },
    DownloadRoot {
        id: i64,
        guid: String,
    },
    RegisterDownload {
        id: i64,
        guid: String,
        path: String,
        root: String,
        duration: i64,
    },
    ProgressState(i64),
    DevicePolicy(String),
    SetDevicePolicy {
        device: String,
        mode: i32,
    },
    ExpiredDownloads(i64),
    List,
    SaveFeed {
        url: String,
        feed: PodcastFeed,
        now: i64,
    },
    Policy {
        id: i64,
        latest: i32,
        delete_days: Option<u32>,
    },
    Progress {
        id: i64,
        guid: String,
        seconds: u64,
        now: i64,
    },
    Listened {
        id: i64,
        guid: String,
        listened: bool,
        now: i64,
    },
    Download {
        id: i64,
        guid: String,
        path: Option<String>,
    },
    Duration {
        id: i64,
        guid: String,
        seconds: i64,
    },
    Unsubscribe(i64),
}

pub enum PodcastStoreReply {
    DownloadRoot(Option<String>),
    ProgressState(u64, bool),
    DevicePolicy(i32),
    Downloads(Vec<(i64, String)>),
    Subscriptions(Vec<PodcastSubscription>),
    Saved(i64),
    Done,
}

impl SqliteLibraryStore {
    pub(crate) fn execute_podcast_command(
        &self,
        command: PodcastStoreCommand,
    ) -> StoreResult<PodcastStoreReply> {
        use PodcastStoreCommand as C;
        match command {
            C::Checked { id, guid, checked } => { self.connection_guard()?.execute("UPDATE podcast_episodes SET checked=?3 WHERE subscription_id=?1 AND (?2 IS NULL OR guid=?2)", params![id,guid,checked])?; }
            C::Configure { id, latest, delete_days, oldest_first, keep_limit } => {
                self.connection_guard()?.execute("UPDATE podcast_subscriptions SET auto_download=?2,delete_after_days=?3,oldest_first=?4,keep_limit=?5 WHERE id=?1", params![id,latest,delete_days,oldest_first,keep_limit])?;
            }
            C::DownloadRoot { id, guid } => return Ok(PodcastStoreReply::DownloadRoot(self.connection_guard()?.query_row("SELECT downloaded_root FROM podcast_episodes WHERE subscription_id=?1 AND guid=?2", params![id,guid], |row| row.get(0))?)),
            C::RegisterDownload { id, guid, path, root, duration } => {
                self.connection_guard()?.execute("UPDATE podcast_episodes SET downloaded_path=?3,downloaded_root=?4,duration_seconds=?5 WHERE subscription_id=?1 AND guid=?2", params![id,guid,path,root,duration])?;
            }
            C::ProgressState(id) => {
                let state = self.connection_guard()?.query_row("SELECT position_seconds,listened FROM podcast_episodes WHERE id=?1", [id], |row| Ok((row.get::<_,i64>(0)?,row.get(1)?)))?;
                return Ok(PodcastStoreReply::ProgressState(state.0 as u64,state.1));
            }
            C::DevicePolicy(device) => {
                use rusqlite::OptionalExtension;
                return Ok(PodcastStoreReply::DevicePolicy(self.connection_guard()?.query_row("SELECT mode FROM podcast_device_policy WHERE device_id=?1", [device], |row| row.get(0)).optional()?.unwrap_or(0)));
            }
            C::SetDevicePolicy { device, mode } => {
                self.connection_guard()?.execute("INSERT INTO podcast_device_policy VALUES (?1,?2) ON CONFLICT(device_id) DO UPDATE SET mode=excluded.mode", params![device,mode])?;
            }
            C::ExpiredDownloads(now) => {
                let connection = self.connection_guard()?;
                let mut statement = connection.prepare("SELECT e.subscription_id,e.guid FROM podcast_episodes e JOIN podcast_subscriptions s ON e.subscription_id=s.id WHERE e.downloaded_path IS NOT NULL AND e.listened=1 AND e.listened_at IS NOT NULL AND s.delete_after_days IS NOT NULL AND e.listened_at<=?1-s.delete_after_days*86400")?;
                return Ok(PodcastStoreReply::Downloads(statement.query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<Vec<_>, _>>()?));
            }
            C::List => return self.podcast_subscriptions().map(PodcastStoreReply::Subscriptions),
            C::SaveFeed { url, feed, now } => return self.save_podcast_feed(&url, &feed, now).map(PodcastStoreReply::Saved),
            C::Policy { id, latest, delete_days } => self.set_podcast_policy(id, latest, delete_days)?,
            C::Progress { id, guid, seconds, now } => self.save_podcast_progress(id, &guid, seconds, now)?,
            C::Listened { id, guid, listened, now } => self.mark_podcast_listened(id, &guid, listened, now)?,
            C::Download { id, guid, path } => self.set_podcast_download(id, &guid, path.as_deref())?,
            C::Duration { id, guid, seconds } => { self.connection_guard()?.execute("UPDATE podcast_episodes SET duration_seconds=?3 WHERE subscription_id=?1 AND guid=?2", params![id,guid,seconds])?; }
            C::Unsubscribe(id) => self.unsubscribe_podcast(id)?,
        }
        Ok(PodcastStoreReply::Done)
    }
}

impl SqliteLibraryStore {
    /// Actualiza metadatos del feed sin perder descargas, marcas ni posiciones.
    pub fn save_podcast_feed(
        &self,
        feed_url: &str,
        feed: &PodcastFeed,
        now: i64,
    ) -> StoreResult<i64> {
        let mut connection = self.connection_guard()?;
        let transaction = connection.transaction()?;
        transaction.execute("INSERT INTO podcast_subscriptions(feed_url,title,artwork_url,youtube,last_checked,author,description) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(feed_url) DO UPDATE SET title=excluded.title,artwork_url=excluded.artwork_url,youtube=excluded.youtube,last_checked=excluded.last_checked,author=excluded.author,description=excluded.description",
            params![feed_url, feed.title, feed.artwork_url, feed.youtube, now, feed.author, feed.description])?;
        let id: i64 = transaction.query_row(
            "SELECT id FROM podcast_subscriptions WHERE feed_url=?1",
            [feed_url],
            |row| row.get(0),
        )?;
        transaction.execute(
            "UPDATE podcast_episodes SET feed_order=feed_order+10000 WHERE subscription_id=?1",
            [id],
        )?;
        for (order, episode) in feed.episodes.iter().enumerate() {
            transaction.execute("INSERT INTO podcast_episodes(subscription_id,guid,title,media_url,published,duration_seconds,feed_order,description,explicit,artwork_url) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(subscription_id,guid) DO UPDATE SET title=excluded.title,media_url=excluded.media_url,published=excluded.published,duration_seconds=CASE WHEN excluded.duration_seconds>0 THEN excluded.duration_seconds ELSE podcast_episodes.duration_seconds END,feed_order=excluded.feed_order,description=excluded.description,explicit=excluded.explicit,artwork_url=excluded.artwork_url",
                params![id, episode.guid, episode.title, episode.media_url, episode.published, i64::try_from(episode.duration_seconds).unwrap_or(i64::MAX), order as i64, episode.description, episode.explicit, episode.artwork_url])?;
        }
        transaction.commit()?;
        Ok(id)
    }

    pub fn podcast_subscriptions(&self) -> StoreResult<Vec<PodcastSubscription>> {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare("SELECT id,feed_url,title,artwork_url,youtube,auto_download,delete_after_days,author,description,oldest_first,last_checked,keep_limit FROM podcast_subscriptions ORDER BY title,id")?;
        let mut subscriptions = statement
            .query_map([], |row| {
                Ok(PodcastSubscription {
                    last_checked: row.get(10)?,
                    keep_limit: row.get(11)?,
                    oldest_first: row.get(9)?,
                    artwork_path: None,
                    id: row.get(0)?,
                    feed_url: row.get(1)?,
                    feed: PodcastFeed {
                        author: row.get(7)?,
                        description: row.get(8)?,
                        title: row.get(2)?,
                        artwork_url: row.get(3)?,
                        youtube: row.get(4)?,
                        episodes: Vec::new(),
                    },
                    auto_download: row.get(5)?,
                    delete_after_days: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut episodes = connection.prepare("SELECT guid,title,media_url,published,duration_seconds,position_seconds,listened,downloaded_path,id,description,checked,explicit,artwork_url FROM podcast_episodes WHERE subscription_id=?1 ORDER BY feed_order,id DESC")?;
        for subscription in &mut subscriptions {
            subscription.feed.episodes = episodes
                .query_map([subscription.id], |row| {
                    Ok(PodcastEpisode {
                        checked: row.get(10)?,
                        explicit: row.get(11)?,
                        downloaded_bytes: 0,
                        description: row.get(9)?,
                        id: row.get(8)?,
                        guid: row.get(0)?,
                        title: row.get(1)?,
                        media_url: row.get(2)?,
                        published: row.get(3)?,
                        duration_seconds: row.get::<_, i64>(4)? as u64,
                        position_seconds: row.get::<_, i64>(5)? as u64,
                        listened: row.get(6)?,
                        downloaded_path: row.get(7)?,
                        artwork_url: row.get(12)?,
                        artwork_path: None,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
        }
        Ok(subscriptions)
    }

    pub fn set_podcast_policy(
        &self,
        id: i64,
        auto_download: i32,
        delete_after_days: Option<u32>,
    ) -> StoreResult<()> {
        self.connection_guard()?.execute(
            "UPDATE podcast_subscriptions SET auto_download=?2,delete_after_days=?3 WHERE id=?1",
            params![id, auto_download, delete_after_days],
        )?;
        Ok(())
    }

    pub fn save_podcast_progress(
        &self,
        id: i64,
        guid: &str,
        seconds: u64,
        now: i64,
    ) -> StoreResult<()> {
        // Sustain300e: aritmética entera sin desbordar al comparar con el 90 %.
        let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
        self.connection_guard()?.execute("UPDATE podcast_episodes SET position_seconds=CASE WHEN duration_seconds>0 THEN MIN(?3,duration_seconds) ELSE ?3 END, listened=CASE WHEN duration_seconds>0 AND CAST(?3 AS REAL)>=duration_seconds*0.9 THEN 1 ELSE listened END, listened_at=CASE WHEN duration_seconds>0 AND CAST(?3 AS REAL)>=duration_seconds*0.9 THEN COALESCE(listened_at,?4) ELSE listened_at END WHERE subscription_id=?1 AND guid=?2", params![id,guid,seconds,now])?;
        Ok(())
    }

    pub fn mark_podcast_listened(
        &self,
        id: i64,
        guid: &str,
        listened: bool,
        now: i64,
    ) -> StoreResult<()> {
        self.connection_guard()?.execute("UPDATE podcast_episodes SET listened=?3,listened_at=CASE WHEN ?3 THEN ?4 ELSE NULL END WHERE subscription_id=?1 AND guid=?2", params![id,guid,listened,now])?;
        Ok(())
    }

    pub fn set_podcast_download(&self, id: i64, guid: &str, path: Option<&str>) -> StoreResult<()> {
        self.connection_guard()?.execute("UPDATE podcast_episodes SET downloaded_path=?3,downloaded_root=NULL WHERE subscription_id=?1 AND guid=?2", params![id,guid,path])?;
        Ok(())
    }

    pub fn unsubscribe_podcast(&self, id: i64) -> StoreResult<()> {
        self.connection_guard()?
            .execute("DELETE FROM podcast_subscriptions WHERE id=?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_preserves_progress_and_downloads_and_adds_new_episodes() {
        let store = SqliteLibraryStore::open_in_memory().expect("base temporal");
        let episode = PodcastEpisode {
            checked: true,
            explicit: Some(true),
            downloaded_bytes: 0,
            description: "Descripción del episodio".into(),
            id: 0,
            guid: "one".into(),
            title: "Uno".into(),
            media_url: "https://example.org/one.mp3".into(),
            published: String::new(),
            duration_seconds: 100,
            position_seconds: 0,
            listened: false,
            downloaded_path: None,
            artwork_url: Some("https://example.org/ep1.jpg".into()),
            artwork_path: None,
        };
        let mut feed = PodcastFeed {
            author: "Autor de prueba".into(),
            description: "Descripción de prueba".into(),
            title: "Programa".into(),
            artwork_url: None,
            youtube: false,
            episodes: vec![episode],
        };
        let id = store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("feed");
        store
            .save_podcast_progress(id, "one", 90, 2)
            .expect("posición");
        store
            .set_podcast_download(id, "one", Some("/tmp/test-podcast.mp3"))
            .expect("descarga");
        store
            .execute_podcast_command(PodcastStoreCommand::Checked {
                id,
                guid: Some("one".into()),
                checked: false,
            })
            .expect("casilla");
        store
            .execute_podcast_command(PodcastStoreCommand::Configure {
                id,
                latest: 3,
                delete_days: None,
                oldest_first: true,
                keep_limit: 5,
            })
            .expect("ajustes");
        let mut new = feed.episodes[0].clone();
        new.guid = "two".into();
        feed.episodes.insert(0, new);
        store
            .save_podcast_feed("https://example.org/rss", &feed, 3)
            .expect("actualización");
        let subscriptions = store.podcast_subscriptions().expect("leer");
        assert_eq!(subscriptions.len(), 1);
        assert_eq!(subscriptions[0].feed.author, feed.author);
        assert_eq!(subscriptions[0].feed.description, feed.description);
        assert_eq!(subscriptions[0].feed.episodes.len(), 2);
        let old = &subscriptions[0].feed.episodes[1];
        assert!(old.listened);
        assert!(!old.checked);
        assert_eq!(old.explicit, Some(true));
        assert_eq!(old.description, "Descripción del episodio");
        assert!(subscriptions[0].oldest_first);
        assert_eq!(subscriptions[0].keep_limit, 5);
        assert_eq!(old.position_seconds, 90);
        assert_eq!(
            old.downloaded_path.as_deref(),
            Some("/tmp/test-podcast.mp3")
        );
        assert_eq!(subscriptions[0].auto_download, 3);
        assert!(store.set_podcast_policy(id, 2, None).is_err());
        store.unsubscribe_podcast(id).expect("eliminar suscripción");
        assert!(store.podcast_subscriptions().expect("leer").is_empty());
    }
}
