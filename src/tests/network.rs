use super::*;
use crate::notion::Client;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
type Log = Arc<Mutex<Vec<String>>>;

fn mock(responses: Vec<(u16, String)>) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let log: Log = Default::default();
    let requests = Arc::clone(&log);
    std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        for (status, body) in responses {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(_) if start.elapsed() < Duration::from_secs(8) => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    _ => return,
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut buf = vec![];
            let mut chunk = [0u8; 4096];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
                let req = String::from_utf8_lossy(&buf);
                if let Some((head, data)) = req.split_once("\r\n\r\n") {
                    let head = head.to_lowercase();
                    if head.contains("transfer-encoding: chunked") {
                        if data.ends_with("0\r\n\r\n") {
                            break;
                        }
                    } else {
                        let len = head
                            .lines()
                            .find_map(|s| s.strip_prefix("content-length: "))
                            .and_then(|n| n.parse::<usize>().ok())
                            .unwrap_or_default();
                        if data.len() >= len {
                            break;
                        }
                    }
                }
            }
            let request = String::from_utf8_lossy(&buf);
            let line = request.lines().next().unwrap_or_default();
            let data = request.split_once("\r\n\r\n").map_or("", |(_, data)| data);
            requests.lock().unwrap().push(format!("{line}\n{data}"));
            let response = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (url, log)
}

#[test]
fn depth_boundary_is_not_an_empty_leaf() {
    let responses=(0..6).map(|d|{
        (200,json!({"results":[{"id":format!("n{d}"),"type":"bulleted_list_item","bulleted_list_item":{"rich_text":[]},"has_children":d<5}]}).to_string())
    }).collect();
    let (url, _) = mock(responses);
    let items = Client::at(&url).block_children("root").unwrap();
    let parent = notion::find_block(&items, "n3").unwrap();
    assert!(
        parent.unloaded || !parent.children.is_empty(),
        "A parent with has_children=true became a leaf"
    );
}

fn wait_for_done(w: &Worker) -> Done {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        if let Some(d) = w.take().into_iter().next() {
            return d;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("No response from test worker")
}

#[test]
fn replacement_reports_failure_to_remove_original() {
    let (url, log) = mock(vec![
        (
            200,
            json!({"results":[{"id":"new","type":"paragraph","paragraph":{"rich_text":[]}}]})
                .to_string(),
        ),
        (403, json!({"message":"Cannot remove original"}).to_string()),
    ]);
    let w = Worker::at(&url, Arc::new(|| {}));
    w.send(Job::Replace {
        page: "p".into(),
        parent: "p".into(),
        old: "old".into(),
        new: NewBlock::paragraph("moved"),
        at: notion::Place::End,
        temp: "local-42".into(),
    });
    let result = wait_for_done(&w);
    let log = log.lock().unwrap();
    assert!(log[0].starts_with("PATCH /v1/blocks/p/children"));
    assert!(log[1].starts_with("DELETE /v1/blocks/old"));
    assert!(
        !matches!(result, Done::Placed { .. }),
        "Treated the replacement as complete after DELETE 403"
    );
}

#[test]
fn html_503_is_transient() {
    let (url, _) = mock(vec![(503, "<html>Service unavailable</html>".into())]);
    let err = Client::at(&url).set_checked("a", true).unwrap_err();
    assert!(
        notion::is_transient(&err),
        "Retry classification lost HTTP 503: {err}"
    );
}

#[test]
fn upload_503_is_transient() {
    let (url, _) = mock(vec![
        (200, json!({"id":"f"}).to_string()),
        (
            503,
            json!({"message":"Temporarily unavailable"}).to_string(),
        ),
    ]);
    let err = Client::at(&url)
        .upload("note.txt", "text/plain", b"note")
        .unwrap_err();
    assert!(
        notion::is_transient(&err),
        "Retry classification lost file upload HTTP 503: {err}"
    );
}

#[test]
fn failed_saved_view_does_not_silently_drop_filter() {
    let (url, log) = mock(vec![
        (503, "{}".into()),
        (
            200,
            json!({"results":[{"id":"outside-filter","properties":{}}]}).to_string(),
        ),
    ]);
    let filter = json!({"property":"Status","status":{"equals":"Done"}});
    let rows = Client::at(&url).view_rows("projects", &[], Some(&filter), None);
    let reqs = log.lock().unwrap();
    assert!(reqs[0].contains("Status"));
    assert!(
        rows.is_err() || reqs.iter().all(|r| r.contains("Status")),
        "Reported unfiltered results as a saved view after a server error"
    );
}

#[test]
fn comments_paginate() {
    let (url, _) = mock(vec![
        (
            200,
            json!({"results":[{"id":"a"}],"has_more":true,"next_cursor":"cursor"}).to_string(),
        ),
        (
            200,
            json!({"results":[{"id":"b"}],"has_more":false}).to_string(),
        ),
    ]);
    let comments = Client::at(&url).comments("p").unwrap();
    assert_eq!(comments.len(), 2, "Lost the second page of comments");
}

fn wait_for_idle(w: &Worker) {
    let start = Instant::now();
    while !w.idle() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(w.idle(), "the queue did not drain");
}

#[test]
fn retrying_a_partial_move_does_not_append_twice() {
    let (api, requests) = mock(vec![
        (
            200,
            json!({"results":[{"id":"made","type":"paragraph","paragraph":{"rich_text":[]}}]})
                .to_string(),
        ),
        (403, "{}".into()),
        (200, "{}".into()),
        (200, "{}".into()),
    ]);
    let worker = Worker::at(&api, Arc::new(|| {}));
    worker.send(Job::Replace {
        page: "p".into(),
        parent: "p".into(),
        old: "before".into(),
        new: NewBlock::paragraph("example"),
        at: notion::Place::End,
        temp: "local-1".into(),
    });
    worker.send(Job::Edit {
        block: "local-1".into(),
        kind: "paragraph",
        text: notion::Text::plain("next"),
    });
    assert!(matches!(wait_for_done(&worker), Done::RemovalFailed { .. }));
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert!(worker.retry());
    wait_for_idle(&worker);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(requests[2].starts_with("DELETE /v1/blocks/before "));
    assert!(requests[3].starts_with("PATCH /v1/blocks/made "));
}

#[test]
fn unsaved_page_holds_later_edits_until_creation_is_retried() {
    let (api, log) = mock(vec![
        (403, "{}".into()),
        (200, json!({"id":"p1"}).to_string()),
        (200, "{}".into()),
    ]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(Job::CreatePage {
        source: None,
        parent: Parent::Page("home".into()),
        title_prop: "title".into(),
        title: "test".into(),
        temp: "local-1".into(),
    });
    w.send(Job::Rename {
        id: "local-1".into(),
        kind: Kind::Page,
        title_prop: "title".into(),
        title: "renamed".into(),
    });
    assert!(matches!(wait_for_done(&w), Done::CreateFailed { .. }));
    assert!(!w.idle());
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(w.retry());
    wait_for_idle(&w);
    assert!(log.lock().unwrap()[2].starts_with("PATCH /v1/pages/p1 "));
}

#[test]
fn ambiguous_create_requires_a_decision() {
    let (url, log) = mock(vec![(503, "{}".into())]);
    let w = Worker::at(&url, Arc::new(|| {}));
    w.send(Job::CreatePage {
        source: None,
        parent: Parent::Page("home".into()),
        title_prop: "title".into(),
        title: "test".into(),
        temp: "local-1".into(),
    });
    assert!(matches!(wait_for_done(&w),Done::WriteFailed(e) if e.contains("duplicate")));
    assert!(!w.idle());
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn only_a_confirmed_edit_replaces_the_offline_copy() {
    let (api, _) = mock(vec![(403, "{}".into()), (200, "{}".into())]);
    let key = "fixture-confirmed-write";
    let mut s = App::demo();
    s.worker = Some(Worker::with_cache(&api, key, Arc::new(|| {})));
    s.cache_doc("home");
    s.flush_cache();
    let checked = || {
        let mut d = cache::load_doc(key, "home").unwrap();
        let b = notion::find_block(d.blocks_mut().unwrap(), "h-t2").unwrap();
        matches!(&b.kind, BlockKind::Todo { checked: true, .. })
    };
    assert!(!checked());
    s.set_checked("h-t2", true);
    let d = wait_for_done(s.worker.as_ref().unwrap());
    assert!(matches!(d, Done::WriteFailed(_)));
    s.apply(d, 1.0);
    s.flush_cache();
    assert!(
        !checked(),
        "A refused save leaked into the confirmed snapshot"
    );
    let w = s.worker.as_ref().unwrap();
    assert!(w.retry());
    wait_for_idle(w);
    let start = Instant::now();
    while s.unsaved() && start.elapsed() < Duration::from_secs(2) {
        for d in s.worker.as_ref().unwrap().take() {
            s.apply(d, 2.0);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    s.flush_cache();
    assert!(checked());
    assert!(!s.unsaved());
    cache::forget_doc(key, "home");
}

#[test]
fn database_queries_the_source_selected_by_the_saved_view() {
    let (api,log)=mock(vec![
        (200,json!({"data_sources":[{"id":"other","name":"Other"},{"id":"selected","name":"Selected"}]}).to_string()),
        (200,json!({"results":[{"id":"v"}]}).to_string()),
        (200,json!({"id":"v","type":"table","name":"View","data_source_id":"selected"}).to_string()),
        (200,json!({"properties":{"Subject":{"id":"title","type":"title"}}}).to_string()),
        (200,json!({"results":[]}).to_string()),
    ]);
    let d = Client::at(&api).open("db", Kind::Database).unwrap();
    let Body::Database { source, views, .. } = d.body else {
        unreachable!()
    };
    assert_eq!(source, "selected");
    assert!(views.iter().any(|v| v.name == "Other"));
    assert!(
        log.lock()
            .unwrap()
            .last()
            .unwrap()
            .starts_with("POST /v1/data_sources/selected/query")
    );
}

#[test]
fn query_continues_across_the_original_five_hundred_row_limit() {
    let mut replies = vec![];
    for i in 0..6 {
        let n = if i == 5 { 1 } else { 100 };
        let items = (0..n)
            .map(|j| json!({"id":format!("row-{}",100*i+j),"properties":{}}))
            .collect::<Vec<_>>();
        replies.push((
            200,
            json!({"results":items,"has_more":i<5,"next_cursor":format!("next-{i}")}).to_string(),
        ));
    }
    let (api, requests) = mock(replies);
    let client = Client::at(&api);
    let first = client.view_rows("db", &[], None, None).unwrap();
    assert_eq!(first.rows.len(), 500);
    let next = client
        .query_rows("db", &[], None, None, first.next)
        .unwrap();
    assert_eq!(next.rows.len(), 1);
    assert_eq!(next.rows[0].id, "row-500");
    assert!(next.next.is_none());
    assert!(requests.lock().unwrap().last().unwrap().contains("next-4"));
}

#[test]
fn views_include_the_thirteenth_across_cursors() {
    let mut replies = Vec::new();
    for (start, end, more) in [(0, 12, true), (12, 13, false)] {
        let ids = (start..end)
            .map(|i| json!({"id":format!("v{i}")}))
            .collect::<Vec<_>>();
        replies.push((
            200,
            json!({"results":ids,"has_more":more,"next_cursor":"more-views"}).to_string(),
        ));
        for i in start..end {
            replies.push((
                200,
                json!({"id":format!("v{i}"),"type":"table","data_source_id":"ds"}).to_string(),
            ));
        }
    }
    let (api, log) = mock(replies);
    let views = Client::at(&api).views("db").unwrap();
    assert_eq!(views.len(), 13);
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("start_cursor=more-views"))
    );
}

#[test]
fn new_rows_use_the_displayed_source_without_reselecting_the_first_one() {
    let (api, log) = mock(vec![(200, json!({"id":"row"}).to_string())]);
    Client::at(&api)
        .create_in(
            &Parent::Database("container".into()),
            Some("chosen"),
            "Project",
            "Build",
        )
        .unwrap();
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 1);
    assert!(log[0].starts_with("POST /v1/pages "));
    let body: serde_json::Value = serde_json::from_str(log[0].split_once('\n').unwrap().1).unwrap();
    assert_eq!(body["parent"], json!({ "data_source_id": "chosen" }));
    assert_eq!(
        body["properties"]["Project"]["title"][0]["text"]["content"],
        "Build"
    );
}

#[test]
fn loading_more_appends_rows_and_keeps_view_state() {
    let (api, log) = mock(vec![(
        200,
        json!({"results":[{"id":"sixth","properties":{}}]}).to_string(),
    )]);
    let mut s = App::demo();
    s.navigate("roadmap", true);
    if let Some(Body::Database { next_cursor, .. }) = s.current_doc_mut().map(|d| &mut d.body) {
        *next_cursor = Some("rows-cursor".into());
    }
    s.db.filter = "Offline".into();
    s.worker = Some(Worker::at(&api, Arc::new(|| {})));
    s.load_more();
    assert!(s.view_loading);
    let response = wait_for_done(s.worker.as_ref().unwrap());
    s.apply(response, 1.0);
    assert!(!s.view_loading);
    assert_eq!(s.db.filter, "Offline");
    let Body::Database {
        rows, next_cursor, ..
    } = &s.current_doc().unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5].id, "sixth");
    assert!(next_cursor.is_none());
    assert!(log.lock().unwrap()[0].contains("rows-cursor"));
}

fn upload_job(temp: &str, after: &str, data: Result<&[u8], &str>) -> Job {
    Job::Upload {
        kind: "file",
        name: "test.txt".into(),
        mime: "text/plain".into(),
        page: "page".into(),
        parent: "page".into(),
        at: notion::Place::After(after.into()),
        temp: temp.into(),
        bytes: Arc::new(std::sync::OnceLock::from(
            data.map(Arc::from).map_err(str::to_owned),
        )),
    }
}

#[test]
fn a_failed_file_does_not_break_the_next_insertion_or_undo() {
    let (api, log) = mock(vec![
        (
            200,
            json!({"results":[{"id":"made","type":"paragraph","paragraph":{"rich_text":[]}}]})
                .to_string(),
        ),
        (200, "{}".to_owned()),
    ]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(upload_job("local-file", "anchor", Err("No such file")));
    w.send(Job::Append {
        page: "page".into(),
        parent: "page".into(),
        new: NewBlock::paragraph("Next"),
        at: notion::Place::After("local-file".into()),
        temp: "local-next".into(),
    });
    w.send(Job::Delete {
        block: "local-file".into(),
    });
    wait_for_idle(&w);
    let log = log.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(log[0].split_once('\n').unwrap().1).unwrap();
    assert_eq!(body["position"]["after_block"]["id"], "anchor");
    assert_eq!(log.len(), 1);
}

#[test]
fn an_interrupted_file_transfer_retries_before_any_block_is_created() {
    let (api, log) = mock(vec![
        (200, json!({"id":"first"}).to_string()),
        (503, "{}".to_string()),
        (200, json!({"id":"second"}).to_string()),
        (200, json!({"status":"uploaded"}).to_string()),
        (
            200,
            json!({"results":[{"id":"file","type":"file","file":{"name":"test.txt"}}]}).to_string(),
        ),
    ]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(upload_job("local-file", "anchor", Ok(b"Hello")));
    assert!(matches!(wait_for_done(&w), Done::Waiting));
    wait_for_idle(&w);
    let log = log.lock().unwrap();
    assert_eq!(log.iter().filter(|s| s.starts_with("PATCH ")).count(), 1);
    assert!(log[4].contains("second"));
}

#[test]
fn retry_of_an_ambiguous_file_append_reuses_the_finished_upload() {
    let (api, log) = mock(vec![
        (200, json!({"id":"staged"}).to_string()),
        (200, json!({"status":"uploaded"}).to_string()),
        (503, "{}".to_string()),
        (
            200,
            json!({"results":[{"id":"file","type":"file","file":{"name":"test.txt"}}]}).to_string(),
        ),
    ]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(upload_job("local-file", "anchor", Ok(b"Hello")));
    assert!(matches!(wait_for_done(&w), Done::WriteFailed(_)));
    assert_eq!(log.lock().unwrap().len(), 3);
    assert!(w.retry());
    let start = Instant::now();
    while log.lock().unwrap().len() < 4 && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = log.lock().unwrap();
    assert_eq!(log[2], log[3]);
}

#[test]
fn an_immediate_workspace_change_applies_the_last_acknowledgement() {
    let (api, _) = mock(vec![(200, "{}".into())]);
    let key = "switch-after-confirmation";
    let mut s = App::demo();
    s.worker = Some(Worker::with_cache(&api, key, Arc::new(|| {})));
    s.set_checked("h-t2", true);
    wait_for_idle(s.worker.as_ref().unwrap());
    assert!(s.can_change_workspace(1.));
    let mut doc = cache::load_doc(key, "home").expect("confirmed document on disk");
    let b = notion::find_block(doc.blocks_mut().unwrap(), "h-t2").unwrap();
    assert!(matches!(b.kind, BlockKind::Todo { checked: true, .. }));
    cache::forget_doc(key, "home");
}

#[test]
fn disconnect_stops_the_old_comment_scan() {
    let (api, log) = mock(vec![
        (200, json!({"results":[]}).to_string()),
        (200, json!({"results":[]}).to_string()),
        (200, json!({"results":[]}).to_string()),
    ]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(Job::ScanComments {
        blocks: vec!["one".into(), "two".into()],
    });
    let start = Instant::now();
    while log.lock().unwrap().is_empty() && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let next = w.fresh();
    drop(w);
    next.send(Job::Comments { page: "new".into() });
    assert!(matches!(
        wait_for_done(&next),
        Done::Comments {
            comments: Ok(_),
            ..
        }
    ));
    std::thread::sleep(Duration::from_millis(480));
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[1].contains("block_id=new"));
}

#[test]
fn a_missing_id_in_a_successful_response_is_not_a_saved_page() {
    let (api, log) = mock(vec![(200, "{}".into()), (200, "{}".into())]);
    let w = Worker::at(&api, Arc::new(|| {}));
    w.send(Job::CreatePage {
        source: None,
        parent: Parent::Page("home".into()),
        title_prop: "title".into(),
        title: "Build".into(),
        temp: "local-1".into(),
    });
    w.send(Job::Rename {
        id: "local-1".into(),
        kind: Kind::Page,
        title_prop: "title".into(),
        title: "Renamed".into(),
    });
    assert!(matches!(wait_for_done(&w),Done::WriteFailed(e) if e.contains("duplicate")));
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn trash_then_undo_caches_the_parent_and_its_restored_children() {
    let (api, _) = mock(vec![
        (200, "{}".into()),
        (200, "{}".into()),
        (200, "{}".into()),
        (200, json!({"results":[]}).to_string()),
    ]);
    let key = "trash-restore";
    let mut s = App::demo();
    s.navigate("trip", true);
    s.navigate("trip-packing", true);
    s.navigate("home", true);
    s.worker = Some(Worker::with_cache(&api, key, Arc::new(|| {})));
    for id in ["trip", "trip-packing"] {
        s.cache_doc(id);
    }
    s.flush_cache();
    s.ask_trash("trip");
    s.trash(1.);
    s.undo_trash();
    wait_for_idle(s.worker.as_ref().unwrap());
    assert!(s.can_change_workspace(2.));
    assert!(cache::load_doc(key, "trip-packing").is_some());
    assert!(cache::load_doc(key, "trip").is_some());
}

#[test]
fn deleting_a_page_updates_parent_links_in_the_offline_copy() {
    let (api, _) = mock(vec![(200, "{}".into())]);
    let key = "trash-link";
    let mut s = App::demo();
    s.navigate("recipes", true);
    s.worker = Some(Worker::with_cache(&api, key, Arc::new(|| {})));
    s.cache_doc("home");
    s.ask_trash("reading");
    s.trash(1.);
    wait_for_idle(s.worker.as_ref().unwrap());
    assert!(s.can_change_workspace(2.));
    let mut home = cache::load_doc(key, "home").unwrap();
    assert!(notion::find_block(home.blocks_mut().unwrap(), "reading").is_none());
}

#[test]
fn a_rejected_write_exposes_reconnect_and_keeps_later_edits_queued() {
    let (api, log) = mock(vec![
        (401, "{}".into()),
        (200, "{}".into()),
        (200, "{}".into()),
    ]);
    let mut s = App::demo();
    s.sync = Sync::Ready;
    s.set_workspace(Some("active".into()));
    s.worker = Some(Worker::at(&api, Arc::new(|| {})));
    s.set_checked("h-t2", true);
    s.set_block_text("h-t3", notion::Text::plain("Also queued"));
    let failed = wait_for_done(s.worker.as_ref().unwrap());
    s.apply(failed, 1.);
    assert_eq!(s.sync, Sync::Failed(notion::AUTH_ERROR.into()));
    assert!(s.unsaved());
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(!s.can_change_workspace(1.));
    let identity = |id: &str| notion::Me {
        first_name: None,
        workspace_id: id.into(),
        workspace_name: "Restored".into(),
    };
    s.accept_connection("wrong-target".into(), identity("other"), 2., |_, _| {
        panic!("different workspace must be refused")
    });
    assert_eq!(s.workspace.as_deref(), Some("active"));
    s.accept_connection("renewed".into(), identity("active"), 3., |id, token| {
        assert_eq!((id, token), ("active", "renewed"));
        Ok(())
    });
    assert!(s.unsaved());
    assert_eq!(s.sync, Sync::Ready);
    assert_eq!(
        log.lock().unwrap().len(),
        1,
        "reconnection itself must not replay"
    );
    assert!(s.worker.as_ref().unwrap().retry());
    wait_for_idle(s.worker.as_ref().unwrap());
    assert!(s.can_change_workspace(4.));
    let requests = log.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0], requests[1]);
    assert!(requests[2].contains("Also queued"));
}

#[test]
fn retry_of_an_inline_database_reuses_the_original_id() {
    let (api, log) = mock(vec![
        (503, "{}".into()),
        (
            200,
            json!({"is_inline":true,"data_sources":[{"id":"books-source"}]}).to_string(),
        ),
        (200, json!({"results":[]}).to_string()),
        (
            200,
            json!({"properties":{"Title":{"id":"title","type":"title"}}}).to_string(),
        ),
        (200, json!({"results":[]}).to_string()),
    ]);
    let mut s = App::demo();
    s.navigate("reading", true);
    s.docs.remove("books");
    s.asked_inline.clear();
    s.worker = Some(Worker::at(&api, Arc::new(|| {})));
    for _ in 0..2 {
        s.want_databases("reading");
        s.want_databases("reading");
        let done = wait_for_done(s.worker.as_ref().unwrap());
        s.apply(done, 1.);
    }
    assert!(s.docs.contains_key("books"));
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 5);
    assert_eq!(log[0], log[1]);
}

#[test]
fn a_failed_image_can_load_again_at_the_same_url() {
    let (api, log) = mock(vec![(503, "{}".into()), (200, "image data".into())]);
    let url = format!("{api}/same.png");
    let mut s = App::demo();
    s.current_doc_mut().unwrap().cover = Some(url.clone());
    s.worker = Some(Worker::at(&api, Arc::new(|| {})));
    s.image_cache = Some(ImageCache::new(Arc::new(|| {})));
    s.want_images("home");
    let failed = wait_for_done(s.worker.as_ref().unwrap());
    s.apply(failed, 1.);
    assert!(s.images[&url].is_err());
    // Simulate Reload clearing failed media before the replacement document arrives.
    s.retry_media();
    s.want_images("home");
    let loaded = wait_for_done(s.worker.as_ref().unwrap());
    assert!(matches!(loaded,Done::Image{bytes:Ok(data),..} if data==b"image data"));
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn transient_view_retry_keeps_every_predicate_and_the_saved_sort() {
    let (api, log) = mock(vec![
        (503, "{}".into()),
        (
            200,
            json!({"results":[{"id":"expected","properties":{}}]}).to_string(),
        ),
    ]);
    let filter = json!({"property":"Status","status":{"equals":"Done"}});
    let sorts = json!([{"property":"Updated","direction":"descending"}]);
    let result = Client::at(&api)
        .view_rows("projects", &[], Some(&filter), Some(&sorts))
        .unwrap();
    assert_eq!(result.rows[0].id, "expected");
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0], log[1]);
    let body: serde_json::Value = serde_json::from_str(log[1].split_once('\n').unwrap().1).unwrap();
    assert_eq!(body["sorts"], sorts);
    assert_eq!(body["filter"], filter);
}

#[test]
fn repeated_or_missing_cursors_are_errors_instead_of_partial_success() {
    for endpoint in ["workspace", "children", "views", "rows", "comments"] {
        let response = json!({"results":[],"has_more":true,"next_cursor":"again"}).to_string();
        let (api, _) = mock(vec![
            (200, response.clone()),
            (200, response),
            (200, json!({"results":[]}).to_string()),
        ]);
        let c = Client::at(&api);
        let error = match endpoint {
            "workspace" => c.workspace().err(),
            "children" => c.block_children("parent").err(),
            "comments" => c.comments("page").err(),
            "views" => c.views("db").err(),
            _ => c.view_rows("db", &[], None, None).err(),
        };
        assert!(
            error.is_some_and(|e| e.contains("cursor")),
            "{endpoint} repeated cursor"
        );
    }
    let (api, _) = mock(vec![(
        200,
        json!({"results":[],"has_more":true}).to_string(),
    )]);
    assert!(Client::at(&api).block_children("p").is_err());
}

#[test]
fn checking_a_release_only_reads_metadata_and_leaves_install_for_later() {
    let name = updater::asset_name().unwrap();
    let release = json!({
        "tag_name":"v9999.0.1",
        "assets":[
            {"name":name, "browser_download_url":"http://127.0.0.1:0/download"},
            {"name":format!("{name}.sha256"),"browser_download_url":"http://127.0.0.1:0/checksum"}
        ]
    });
    let (api, log) = mock(vec![(200, release.to_string())]);
    let found = updater::check_at(&api).unwrap().unwrap();
    assert_eq!(found.version, "9999.0.1");
    assert_eq!(log.lock().unwrap().len(), 1);
    let mut rt = runtime();
    let updates = Updates {
        done: Arc::new(Mutex::new(vec![Update::Available(found)])),
        waker: Arc::new(|| {}),
    };
    rt.update(move |s, tx| {
        s.updates = Some(updates);
        s.auto_update = true;
        s.automatic_check = false;
        s.update = Update::Checking;
        poll(s, 1., tx);
    });
    settle(&mut rt);
    assert!(matches!(rt.state.update, Update::Available(_)));
    assert!(rt.find("update-install").is_some());
}

#[test]
fn reopening_a_saved_view_queries_its_own_source_first() {
    let (api,log)=mock(vec![
        (200,json!({"data_sources":[{"id":"other"},{"id":"active"}]}).to_string()),
        (200,json!({"results":[{"id":"v-all"},{"id":"v-board"}]}).to_string()),
        (200,json!({"id":"v-all","type":"table","data_source_id":"other"}).to_string()),
        (200,json!({"id":"v-board","type":"board","data_source_id":"active","filter":{"property":"Done","checkbox":{"equals":true}}}).to_string()),
        (200,json!({"properties":{"Subject":{"id":"title","type":"title"}}}).to_string()),
        (200,json!({"results":[{"id":"correct","properties":{}}]}).to_string())
    ]);
    let mut s = App::demo();
    s.navigate("roadmap", true);
    s.select_view("v-board");
    s.worker = Some(Worker::at(&api, Arc::new(|| {})));
    s.fetch("roadmap");
    let response = wait_for_done(s.worker.as_ref().unwrap());
    s.apply(response, 1.);
    let log = log.lock().unwrap();
    assert!(log[4].starts_with("GET /v1/data_sources/active "));
    assert!(log[5].contains("Done"));
    assert!(!s.view_loading);
    let Body::Database {
        source,
        rows,
        result_view,
        ..
    } = &s.docs["roadmap"].body
    else {
        unreachable!()
    };
    assert_eq!(source, "active");
    assert_eq!(rows[0].id, "correct");
    assert_eq!(result_view.as_deref(), Some("v-board"));
}

/// A stand-in for Notion that answers by method and path, as many times as it's asked.
fn routed(route: fn(&str) -> (u16, Value)) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let log: Log = Default::default();
    let requests = Arc::clone(&log);
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut buf = vec![];
            let mut chunk = [0u8; 4096];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
                let req = String::from_utf8_lossy(&buf);
                if let Some((head, data)) = req.split_once("\r\n\r\n") {
                    let len = head
                        .to_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ")?.parse::<usize>().ok())
                        .unwrap_or_default();
                    if data.len() >= len {
                        break;
                    }
                }
            }
            let request = String::from_utf8_lossy(&buf);
            let line = request.lines().next().unwrap_or_default().to_owned();
            let target = line.rsplit_once(' ').map_or(line.as_str(), |(t, _)| t);
            requests.lock().unwrap().push(target.to_owned());
            let (status, body) = route(target);
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (url, log)
}

fn rich(text: &str) -> Value {
    json!([{
        "type": "text",
        "text": { "content": text, "link": null },
        "annotations": { "bold": false, "italic": false, "strikethrough": false, "underline": false, "code": false, "color": "default" },
        "plain_text": text,
        "href": null
    }])
}

/// The one page a person shared: a row of a database they didn't share, as Notion's
/// 2026-12-01 API returns it.
fn shared_row() -> Value {
    json!({
        "object": "page",
        "id": "0f1e2d3c-4b5a-4968-8776-655443322110",
        "created_time": "2026-12-14T09:00:00.000Z",
        "last_edited_time": "2026-12-14T09:30:00.000Z",
        "in_trash": false,
        "icon": { "type": "emoji", "emoji": "📝" },
        "cover": null,
        "parent": {
            "type": "data_source_id",
            "data_source_id": "ds-0001",
            "database_id": "db-not-shared"
        },
        "properties": {
            "Name": { "id": "title", "type": "title", "title": rich("Launch notes") }
        },
        "url": "https://app.notion.com/p/0f1e2d3c4b5a49688776655443322110"
    })
}

fn notion_with_a_shared_row(target: &str) -> (u16, Value) {
    match target {
        "POST /v1/search" => (
            200,
            json!({ "object": "list", "results": [shared_row()], "has_more": false, "next_cursor": null }),
        ),
        "GET /v1/users/me" => (
            200,
            json!({
                "object": "user", "id": "bot-1", "type": "bot", "name": "Runtion",
                "bot": { "owner": { "type": "workspace", "workspace": true }, "workspace_id": "ws-1", "workspace_name": "Ji's Notion" }
            }),
        ),
        "GET /v1/pages/0f1e2d3c-4b5a-4968-8776-655443322110" => (200, shared_row()),
        "GET /v1/data_sources/ds-0001" => (
            200,
            json!({ "object": "data_source", "id": "ds-0001", "properties": { "Name": { "id": "title", "type": "title", "title": {} } } }),
        ),
        "GET /v1/blocks/0f1e2d3c-4b5a-4968-8776-655443322110/children?page_size=100" => (
            200,
            json!({
                "object": "list",
                "results": [
                    { "object": "block", "id": "b-1", "type": "heading_2", "has_children": false, "in_trash": false,
                      "heading_2": { "rich_text": rich("Plan"), "color": "default", "is_toggleable": false } },
                    { "object": "block", "id": "b-2", "type": "paragraph", "has_children": false, "in_trash": false,
                      "paragraph": { "rich_text": rich("Ship on Friday."), "color": "default" } }
                ],
                "has_more": false,
                "next_cursor": null
            }),
        ),
        _ => (
            404,
            json!({ "object": "error", "status": 404, "code": "object_not_found", "message": "Not found" }),
        ),
    }
}

#[test]
fn a_shared_database_row_opens_after_connecting() {
    let (api, log) = routed(notion_with_a_shared_row);
    let mut rt = runtime();
    rt.update(|s, _| {
        s.clear_session();
        s.worker = Some(Worker::at(&api, Arc::new(|| {})));
        s.sync = Sync::Loading;
        s.send(Job::Sync);
    });
    let id = "0f1e2d3c-4b5a-4968-8776-655443322110";
    let start = Instant::now();
    while rt.state.current_doc().is_none() && start.elapsed() < Duration::from_secs(6) {
        rt.frame(1. / 60.);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(
        rt.state.current.as_deref(),
        Some(id),
        "requests: {:?}",
        log.lock().unwrap()
    );
    let doc = rt
        .state
        .current_doc()
        .expect("the shared page never opened");
    assert_eq!(doc.title, "Launch notes");
    assert!(matches!(&doc.body, Body::Page { blocks, .. } if blocks.len() == 2));
    settle(&mut rt);
    assert!(rt.find("doc-loading").is_none());
    assert!(rt.find("no-shared-pages").is_none());
    assert_eq!(rt.state.tab_title(rt.state.tabs.active), "Launch notes");
}

#[test]
fn a_failed_reload_during_a_background_sync_does_not_stay_opening() {
    let (api, _) = routed(|_| {
        (
            503,
            json!({ "object": "error", "status": 503, "code": "service_unavailable", "message": "Notion is unavailable." }),
        )
    });
    let mut rt = runtime();
    rt.update(|s, _| {
        s.clear_session();
        s.worker = Some(Worker::at(&api, Arc::new(|| {})));
        s.sync = Sync::Ready;
        s.quiet_sync = true;
        s.send(Job::Sync);
        s.reload();
    });
    let start = Instant::now();
    while rt.state.sync == Sync::Loading && start.elapsed() < Duration::from_secs(6) {
        rt.frame(1. / 60.);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(
        matches!(rt.state.sync, Sync::Failed(_)),
        "{:?}",
        rt.state.sync
    );
    settle(&mut rt);
    assert!(rt.find("doc-loading").is_none());
    assert!(rt.find("retry").is_some());
}

#[path = "outbox.rs"]
mod outbox;
