//! Files the window's pages downloaded, newest first.
//!
//! Engines only name a download by its URL, so a finish is matched to the
//! newest unfinished download of that URL.

use std::path::PathBuf;

/// How many finished downloads are kept; unfinished ones always stay.
const KEPT: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Active,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// Where the file goes. Empty when the engine cannot say.
    pub path: PathBuf,
    pub state: DownloadState,
}

impl Download {
    /// What to call it on screen: the file name, else the URL's last part.
    pub fn name(&self) -> String {
        if let Some(name) = self.path.file_name() {
            return name.to_string_lossy().into_owned();
        }
        let url = self.url.split(['?', '#']).next().unwrap_or("");
        url.trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.url)
            .to_string()
    }
}

#[derive(Debug, Default)]
pub struct Downloads {
    items: Vec<Download>,
    next: u64,
}

impl Downloads {
    pub fn items(&self) -> &[Download] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn started(&mut self, url: String, path: PathBuf) -> u64 {
        self.next += 1;
        let id = self.next;
        self.items.insert(
            0,
            Download {
                id,
                url,
                path,
                state: DownloadState::Active,
            },
        );
        self.trim();
        id
    }

    /// Marks the newest unfinished download of `url` done or failed. A
    /// finish nobody saw start is added as it is.
    pub fn finished(&mut self, url: String, path: Option<PathBuf>, success: bool) {
        let state = if success {
            DownloadState::Done
        } else {
            DownloadState::Failed
        };
        let found = self
            .items
            .iter_mut()
            .find(|d| d.state == DownloadState::Active && d.url == url);
        match found {
            Some(download) => {
                download.state = state;
                if let Some(path) = path.filter(|p| !p.as_os_str().is_empty()) {
                    download.path = path;
                }
            }
            None => {
                let id = self.started(url, path.unwrap_or_default());
                if let Some(download) = self.items.iter_mut().find(|d| d.id == id) {
                    download.state = state;
                }
            }
        }
        self.trim();
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|d| d.id != id);
        self.items.len() != before
    }

    fn trim(&mut self) {
        let mut finished = 0;
        self.items.retain(|d| {
            if d.state == DownloadState::Active {
                return true;
            }
            finished += 1;
            finished <= KEPT
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finish_completes_the_newest_matching_download() {
        let mut downloads = Downloads::default();
        let first = downloads.started("https://a.test/f.zip".into(), "f.zip".into());
        let second = downloads.started("https://a.test/f.zip".into(), "f (1).zip".into());
        downloads.finished("https://a.test/f.zip".into(), None, true);
        assert_eq!(
            downloads.get(second).map(|d| d.state),
            Some(DownloadState::Done)
        );
        assert_eq!(
            downloads.get(first).map(|d| d.state),
            Some(DownloadState::Active)
        );
        downloads.finished("https://a.test/f.zip".into(), None, false);
        assert_eq!(
            downloads.get(first).map(|d| d.state),
            Some(DownloadState::Failed)
        );
    }

    #[test]
    fn names_come_from_the_file_or_the_url() {
        let mut downloads = Downloads::default();
        let id = downloads.started("https://a.test/dir/report.pdf?x=1".into(), PathBuf::new());
        assert_eq!(
            downloads.get(id).map(Download::name).as_deref(),
            Some("report.pdf")
        );
        downloads.finished(
            "https://a.test/dir/report.pdf?x=1".into(),
            Some("C:/Downloads/report (2).pdf".into()),
            true,
        );
        assert_eq!(
            downloads.get(id).map(Download::name).as_deref(),
            Some("report (2).pdf")
        );
    }

    #[test]
    fn only_recent_finished_downloads_are_kept() {
        let mut downloads = Downloads::default();
        let active = downloads.started("https://a.test/big".into(), PathBuf::new());
        for i in 0..KEPT + 5 {
            downloads.finished(format!("https://a.test/{i}"), None, true);
        }
        assert_eq!(downloads.items().len(), KEPT + 1);
        assert!(downloads.get(active).is_some());
    }
}
