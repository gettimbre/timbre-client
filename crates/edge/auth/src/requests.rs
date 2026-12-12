//! `requestId -> url` for `DevTools` network events. The extra-info event that
//! carries cookies and auth headers names only the request id, so the url of
//! a recent request must still be known when it arrives.

use std::collections::{HashMap, VecDeque};

/// Bounded map that forgets the oldest request first.
pub(crate) struct RequestUrls {
    cap: usize,
    urls: HashMap<String, String>,
    order: VecDeque<String>,
}

impl RequestUrls {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            urls: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub(crate) fn insert(&mut self, id: &str, url: &str) {
        if let Some(existing) = self.urls.get_mut(id) {
            url.clone_into(existing);
            return;
        }
        while self.order.len() >= self.cap {
            match self.order.pop_front() {
                Some(old) => {
                    self.urls.remove(&old);
                }
                None => break,
            }
        }
        self.order.push_back(id.to_owned());
        self.urls.insert(id.to_owned(), url.to_owned());
    }

    pub(crate) fn get(&self, id: &str) -> Option<&str> {
        self.urls.get(id).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::RequestUrls;

    #[test]
    fn oldest_request_goes_first_and_new_ones_keep_matching() {
        let mut urls = RequestUrls::new(2);
        urls.insert("1", "https://a/");
        urls.insert("2", "https://b/");
        urls.insert("3", "https://c/");
        assert_eq!(urls.get("1"), None);
        assert_eq!(urls.get("2"), Some("https://b/"));
        assert_eq!(urls.get("3"), Some("https://c/"));

        for n in 0..1000 {
            urls.insert(&n.to_string(), "https://flood/");
        }
        urls.insert("late", "https://api/");
        assert_eq!(urls.get("late"), Some("https://api/"));
    }

    #[test]
    fn redirect_reuses_the_id_without_growing() {
        let mut urls = RequestUrls::new(2);
        urls.insert("1", "https://a/");
        urls.insert("1", "https://a2/");
        urls.insert("2", "https://b/");
        assert_eq!(urls.get("1"), Some("https://a2/"));
        assert_eq!(urls.get("2"), Some("https://b/"));
    }
}
