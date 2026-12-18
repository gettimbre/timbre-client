//! An empty download must not become an offline track.

use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{CacheStore, ServerId, TrackId};
use timbre_edge_storage::{SqliteStorage, failures};

#[test]
fn an_empty_file_is_not_committed_as_a_downloaded_track() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("timbre_empty_dl_{}_{nanos}", std::process::id()));
    let storage = SqliteStorage::open(&dir).unwrap();
    let server = ServerId::new("srv-empty").unwrap();
    let track = TrackId::new("tr-1").unwrap();
    let job = storage
        .start_or_resume_download(&server, "dl-1", &track, Some(0), None, None, 10)
        .unwrap();
    storage
        .append_download_chunk(&server, &job.id, 0, b"", Some(0), None, 20)
        .unwrap();
    let err = storage
        .commit_download_bundle(&server, &job.id, None, &[], 30)
        .expect_err("nothing was downloaded");
    assert_eq!(err.code, failures::DOWNLOAD_INCOMPLETE);
    assert_eq!(storage.read_offline_blob(&server, &track).unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}
