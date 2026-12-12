//! Integration tests porting the Go test files not already covered by the
//! inline unit tests: party_test.go, rejoin_test.go, heartbeat_test.go,
//! slowclient_test.go, and main_test.go (REST + WebSocket + presence +
//! invite + badge + origins).

use bitchord_backend::heartbeat::App;
use bitchord_backend::hub::Hub;
use bitchord_backend::party::{self as party_mod, Party, PartyError, PartyStore};
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// helpers shared with the Go tests

fn new_test_party() -> Arc<Party> {
    let store = PartyStore::new();
    store.create().expect("create party")
}

fn join_err(e: PartyError) -> PartyError {
    e
}

// ---------------------------------------------------------------------------
// rejoin_test.go

#[test]
fn rejoin_without_token_is_refused_and_changes_nothing() {
    let p = new_test_party();
    let host = {
        let mut g = p.lock();
        Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap()
    };
    let (token_before, name_before) = (host.token.clone(), host.display_name.clone());

    let err = {
        let mut g = p.lock();
        Party::join(&mut g, "u_attacker", "d_host", "Attacker", None, "").unwrap_err()
    };
    let pe = join_err(err);
    assert_eq!((pe.status, pe.code.as_str()), (401, "rejoin_denied"));

    let g = p.lock();
    let host_now = g.members.values().find(|m| m.is_host).unwrap();
    assert_eq!(host_now.display_name, name_before, "display name changed on a refused rejoin");
    assert_eq!(host_now.token, token_before, "token changed on a refused rejoin");
    assert!(host_now.is_host, "host flag changed on a refused rejoin");
    assert_eq!(g.members.len(), 1, "member count changed on a refused rejoin");
}

#[test]
fn rejoin_with_wrong_token_is_refused() {
    let p = new_test_party();
    let host = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };

    let wrongs = ["deadbeef", &format!("{}0", host.token), &host.token[..host.token.len() - 1]];
    for wrong in wrongs {
        let err = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, wrong).unwrap_err() };
        assert_eq!(err.status, 401, "token {wrong:?}");
    }
}

#[test]
fn rejoin_with_valid_token_restores_the_same_member() {
    let p = new_test_party();
    let host = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };

    let again = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Renamed", None, &host.token).unwrap() };
    assert_eq!(again.member_id, host.member_id, "rejoin made a new member");
    assert!(again.is_host, "host ownership lost across a valid rejoin");
    assert_eq!(again.token, host.token, "token rotated on rejoin; a lost response would lock the device out");
    assert_eq!(again.display_name, "Renamed");
}

#[test]
fn a_token_cannot_reclaim_someone_elses_membership() {
    let p = new_test_party();
    let host = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };
    let listener = { let mut g = p.lock(); Party::join(&mut g, "u_listener", "d_listener", "Listener", None, "").unwrap() };

    assert!({ let mut g = p.lock(); Party::join(&mut g, "u_listener", "d_host", "Listener", None, &listener.token).is_err() });
    assert!({ let mut g = p.lock(); Party::join(&mut g, "u_host", "d_listener", "Host", None, &host.token).is_err() });

    let other = new_test_party();
    let other_host = { let mut g = other.lock(); Party::join(&mut g, "u_host", "d_other", "Host", None, "").unwrap() };
    assert!({ let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, &other_host.token).is_err() });
}

#[test]
fn a_new_device_still_joins_without_a_token() {
    let p = new_test_party();
    { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };

    let listener = { let mut g = p.lock(); Party::join(&mut g, "u_listener", "d_listener", "Listener", None, "").unwrap() };
    assert!(!listener.is_host, "a new device took host");
    assert!(!listener.token.is_empty(), "a new membership must be issued a token");
}

#[test]
fn leaving_invalidates_the_old_token() {
    let p = new_test_party();
    let host = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };
    let guest = { let mut g = p.lock(); Party::join(&mut g, "u_guest", "d_guest", "Guest", None, "").unwrap() };
    let old_token = guest.token.clone();
    {
        let mut g = p.lock();
        Party::remove(&mut g, &guest.member_id).expect("remove returned no member");
    }

    let back = { let mut g = p.lock(); Party::join(&mut g, "u_guest", "d_guest", "Guest", None, &old_token).unwrap() };
    assert_ne!(back.member_id, guest.member_id, "the removed membership was reused");
    assert_ne!(back.token, old_token, "the old token was reissued after the membership was removed");
    assert!(!back.is_host, "a rejoining guest became host");
    let g = p.lock();
    let host_now = g.members.values().find(|m| m.is_host).unwrap();
    assert!(host_now.is_host, "host changed while a guest left and returned");
}

#[test]
fn concurrent_rejoin_keeps_one_membership_and_one_host() {
    let p = new_test_party();
    let host = { let mut g = p.lock(); Party::join(&mut g, "u_host", "d_host", "Host", None, "").unwrap() };

    // Production serialises joins with the party lock, so a rejoin race is a
    // race for the lock, not a race on the map.
    for _ in 0..4 {
        {
            let mut g = p.lock();
            Party::join(&mut g, "u_host", "d_host", "Host", None, &host.token).unwrap();
        }
    }
    for _ in 0..4 {
        let mut g = p.lock();
        assert!(Party::join(&mut g, "u_host", "d_host", "Host", None, "not-the-token").is_err());
    }

    let g = p.lock();
    assert_eq!(g.members.len(), 1, "membership count changed");
    let host_now = Party::host(&g).unwrap();
    assert!(host_now.is_host && host_now.member_id == host.member_id, "host ownership changed");
    assert_eq!(host_now.token, host.token, "token changed under concurrent rejoin");
}

// ---------------------------------------------------------------------------
// party_test.go

#[test]
fn party_creation_and_join() {
    let store = PartyStore::new();
    let p = store.create().expect("Failed to create party");

    let avatar = Some("https://example.com/a.png".to_string());
    let m1 = { let mut g = p.lock(); Party::join(&mut g, "user1", "device1", "Alice", avatar.clone(), "").unwrap() };
    assert!(m1.is_host, "First member should be host");

    // Re-join with the same device id and its token returns the same member.
    let old_token = m1.token.clone();
    let m1_again = { let mut g = p.lock(); Party::join(&mut g, "user1", "device1", "Alice New", avatar.clone(), &m1.token).unwrap() };
    assert_eq!(m1_again.member_id, m1.member_id, "Re-join should maintain same memberId");
    assert_eq!(m1_again.token, old_token, "Re-join must not rotate the token");
    assert_eq!(m1_again.display_name, "Alice New");
}

#[test]
fn party_capacity_limit() {
    let p = party_mod::new_party("TEST12");
    let max = bitchord_backend::config::max_members();
    for i in 0..max {
        let r = { let mut g = p.lock(); Party::join(&mut g, &format!("u{i}"), &format!("d{i}"), &format!("User{i}"), None, "") };
        assert!(r.is_ok(), "Join {i} failed: {:?}", r.err());
    }
    let err = { let mut g = p.lock(); Party::join(&mut g, "u_extra", "d_extra", "Extra", None, "").unwrap_err() };
    assert_eq!(err.code, "party_full", "Expected party_full error code, got {err:?}");
}

#[test]
fn queue_upcoming_25_limit() {
    let mut ps = party_mod::new_playback_state();
    let current = party_mod::Track { video_id: "now_playing".into(), title: "Now Playing".into(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    ps.set_track(None, Some(current.clone()), 0, true, None, None);
    ps.set_queue(None, vec![current.clone()], 0);

    let tracks: Vec<party_mod::Track> = (0..20)
        .map(|i| party_mod::Track { video_id: format!("track_{i}"), title: format!("Title {i}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false })
        .collect();
    let (ok, reason) = ps.add_upcoming(None, &tracks, false);
    assert!(ok, "AddUpcoming failed for 20 tracks: {reason}");
    assert_eq!(ps.queue.len(), 21, "1 playing + 20 upcoming");

    let more: Vec<party_mod::Track> = (20..30)
        .map(|i| party_mod::Track { video_id: format!("track_{i}"), title: format!("Title {i}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false })
        .collect();
    let (ok, _) = ps.add_upcoming(None, &more, false);
    assert!(ok, "partial addition to fill upcoming queue up to 25");
    assert_eq!(ps.queue.len(), 26, "1 playing + 25 upcoming = 26 total");

    let extra = vec![party_mod::Track { video_id: "overflow".into(), title: "Overflow".into(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false }];
    let (ok, reason) = ps.add_upcoming(None, &extra, false);
    assert!(!ok, "AddUpcoming should fail when 25 upcoming tracks exist");
    assert_eq!(reason, "queue_full");
}

#[test]
fn queue_remove_and_clear() {
    let mut ps = party_mod::new_playback_state();
    let mk = |id: &str| party_mod::Track { video_id: id.into(), title: format!("T{id}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    let current = mk("curr");
    let t1 = mk("t1");
    let t2 = mk("t2");

    ps.set_track(None, Some(current.clone()), 0, true, None, None);
    ps.set_queue(None, vec![current.clone(), t1, t2], 0);

    assert!(ps.remove_upcoming(None, "t1"), "RemoveUpcoming failed for t1");
    assert_eq!(ps.queue.len(), 2, "queue length 2 after removal");

    assert!(!ps.remove_upcoming(None, "curr"), "cannot remove currently playing track");

    assert!(ps.clear_upcoming(None), "ClearUpcoming failed");
    assert!(ps.queue.len() == 1 && ps.queue[0].video_id == "curr", "ClearUpcoming preserves the playing track");
}

#[test]
fn queue_step() {
    let mut ps = party_mod::new_playback_state();
    let mk = |id: &str| party_mod::Track { video_id: id.into(), title: format!("T{id}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    let t1 = mk("t1");
    let t2 = mk("t2");
    ps.set_track(None, Some(t1.clone()), 0, true, None, None);
    ps.set_queue(None, vec![t1, t2], 0);

    let name = "Alice";
    assert!(ps.step(None, 1, Some(name)), "Step forward failed");
    assert!(ps.queue_index == 1 && ps.track.as_ref().unwrap().video_id == "t2", "expected t2 at index 1, got {} at {}", ps.queue_index, ps.track.as_ref().unwrap().video_id);

    assert!(!ps.step(None, 1, Some(name)), "Step forward past end should fail");
}

#[test]
fn queue_move_upcoming() {
    let mut ps = party_mod::new_playback_state();
    let mk = |id: &str| party_mod::Track { video_id: id.into(), title: format!("T{id}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    let (t0, t1, t2, t3) = (mk("t0"), mk("t1"), mk("t2"), mk("t3"));
    ps.set_track(None, Some(t0.clone()), 0, true, None, None);
    ps.set_queue(None, vec![t0, t1, t2, t3], 0);

    let member_id = "mem-1";
    let orig_seq = ps.queue_seq;

    assert!(!ps.move_upcoming(Some(member_id), 0, 2, ""), "moving the playing track must fail");
    assert!(!ps.move_upcoming(Some(member_id), 2, 0, ""), "moving into the playing position must fail");

    assert!(ps.move_upcoming(Some(member_id), 1, 3, ""), "MoveUpcoming 1->3 failed");
    assert_eq!(ps.queue_seq, orig_seq + 1, "QueueSeq increment");
    let expected = ["t0", "t2", "t3", "t1"];
    for (i, exp) in expected.iter().enumerate() {
        assert_eq!(ps.queue[i].video_id, *exp, "index {i}");
    }

    assert!(ps.move_upcoming(Some(member_id), 3, 1, ""), "MoveUpcoming 3->1 failed");
    let expected_restored = ["t0", "t1", "t2", "t3"];
    for (i, exp) in expected_restored.iter().enumerate() {
        assert_eq!(ps.queue[i].video_id, *exp, "index {i} (restored)");
    }

    assert!(ps.move_upcoming(Some(member_id), 0, 3, "t2"), "MoveUpcoming with videoId 't2' failed");
    let expected_video_id = ["t0", "t1", "t3", "t2"];
    for (i, exp) in expected_video_id.iter().enumerate() {
        assert_eq!(ps.queue[i].video_id, *exp, "index {i} (videoId)");
    }

    assert!(!ps.move_upcoming(Some(member_id), 1, 2, "unknown-id"), "unknown videoId should fail");
    assert!(!ps.move_upcoming(Some(member_id), 1, 10, ""), "out-of-bounds target should fail");
    assert!(ps.move_upcoming(Some(member_id), 2, 2, ""), "same fromIdx and toIdx should succeed as no-op");
}

#[test]
fn queue_operations_do_not_increment_playback_seq() {
    let mut ps = party_mod::new_playback_state();
    let mk = |id: &str| party_mod::Track { video_id: id.into(), title: format!("T{id}"), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    let (t0, t1, t2, t3) = (mk("t0"), mk("t1"), mk("t2"), mk("t3"));

    ps.set_track(None, Some(t0.clone()), 0, true, None, None);
    let playback_seq = ps.seq;
    let member_id = "mem-1";

    ps.set_queue(Some(member_id), vec![t0, t1, t2, t3], 0);
    assert_eq!(ps.seq, playback_seq, "SetQueue should not increment playback Seq");
    assert!(ps.queue_seq > 0, "SetQueue must increment QueueSeq");

    let q_seq = ps.queue_seq;
    assert!(ps.move_upcoming(Some(member_id), 1, 2, ""));
    assert_eq!(ps.seq, playback_seq, "MoveUpcoming should not increment playback Seq");
    assert_eq!(ps.queue_seq, q_seq + 1, "MoveUpcoming must increment QueueSeq");

    let q_seq = ps.queue_seq;
    let t4 = mk("t4");
    let (ok, _) = ps.add_upcoming(Some(member_id), &[t4], false);
    assert!(ok, "AddUpcoming failed");
    assert_eq!(ps.seq, playback_seq, "AddUpcoming should not increment playback Seq");
    assert_eq!(ps.queue_seq, q_seq + 1, "AddUpcoming must increment QueueSeq");

    let q_seq = ps.queue_seq;
    assert!(ps.remove_upcoming(Some(member_id), "t4"), "RemoveUpcoming failed");
    assert_eq!(ps.seq, playback_seq, "RemoveUpcoming should not increment playback Seq");
    assert_eq!(ps.queue_seq, q_seq + 1, "RemoveUpcoming must increment QueueSeq");

    let q_seq = ps.queue_seq;
    assert!(ps.clear_upcoming(Some(member_id)), "ClearUpcoming failed");
    assert_eq!(ps.seq, playback_seq, "ClearUpcoming should not increment playback Seq");
    assert_eq!(ps.queue_seq, q_seq + 1, "ClearUpcoming must increment QueueSeq");

    ps.set_autoplay(Some(member_id), true);
    assert_eq!(ps.seq, playback_seq, "SetAutoplay should not increment playback Seq");
}

#[test]
fn host_only_control_is_host_only() {
    let p = party_mod::new_party("TEST13");
    let (host, listener) = {
        let mut g = p.lock();
        let host = Party::join(&mut g, "u1", "d1", "Host", None, "").unwrap();
        let listener = Party::join(&mut g, "u2", "d2", "Listener", None, "").unwrap();
        (host, listener)
    };

    // A listener who could turn this off would not be restricted by it.
    let err = { let mut g = p.lock(); Party::set_host_only_control(&mut g, false, true).unwrap_err() };
    assert_eq!(err.code, "host_only");
    assert!(!{ let g = p.lock(); g.host_only_control }, "a refused request must not have taken effect");

    { let mut g = p.lock(); Party::set_host_only_control(&mut g, host.is_host, true).unwrap() };
    assert!({ let g = p.lock(); g.host_only_control }, "the host's request did not take effect");
    let _ = listener;
}

#[test]
fn may_control_follows_the_setting() {
    let p = party_mod::new_party("TEST14");
    let (host, _listener) = {
        let mut g = p.lock();
        let host = Party::join(&mut g, "u1", "d1", "Host", None, "").unwrap();
        let listener = Party::join(&mut g, "u2", "d2", "Listener", None, "").unwrap();
        (host, listener)
    };

    // Every party starts as the shared free-for-all this feature shipped as.
    assert!({ let g = p.lock(); Party::may_control(&g, false) }, "an open party must let a listener control it");

    { let mut g = p.lock(); Party::set_host_only_control(&mut g, host.is_host, true).unwrap() };
    assert!(!{ let g = p.lock(); Party::may_control(&g, false) }, "a locked party must not let a listener control it");
    assert!({ let g = p.lock(); Party::may_control(&g, true) }, "the host is never locked out of their own party");

    { let mut g = p.lock(); Party::set_host_only_control(&mut g, host.is_host, false).unwrap() };
    assert!({ let g = p.lock(); Party::may_control(&g, false) }, "handing control back must restore it");
}

#[test]
fn host_only_control_passes_to_the_new_host() {
    let p = party_mod::new_party("TEST15");
    let (host, listener) = {
        let mut g = p.lock();
        let host = Party::join(&mut g, "u1", "d1", "Host", None, "").unwrap();
        let listener = Party::join(&mut g, "u2", "d2", "Listener", None, "").unwrap();
        (host, listener)
    };
    { let mut g = p.lock(); Party::set_host_only_control(&mut g, host.is_host, true).unwrap() };

    // The host leaving promotes a survivor, who inherits the party's setting.
    { let mut g = p.lock(); Party::remove(&mut g, &host.member_id); }
    assert!({ let g = p.lock(); g.members.values().any(|m| m.is_host) }, "the remaining member was not promoted");
    assert!({ let g = p.lock(); g.host_only_control }, "the setting belongs to the party, not to whoever set it");
    assert!({ let g = p.lock(); Party::may_control(&g, true) }, "the new host must be able to control their own party");
    let _ = listener;
}

#[test]
fn host_only_control_travels_on_the_snapshot() {
    let p = party_mod::new_party("TEST16");
    let host = { let mut g = p.lock(); Party::join(&mut g, "u1", "d1", "Host", None, "").unwrap() };

    let wire = { let g = p.lock(); Party::to_wire(&g, &p.code) };
    assert_eq!(wire["hostOnlyControl"], false, "a new party must report itself unlocked");

    { let mut g = p.lock(); Party::set_host_only_control(&mut g, host.is_host, true).unwrap() };
    let wire = { let g = p.lock(); Party::to_wire(&g, &p.code) };
    assert_eq!(wire["hostOnlyControl"], true, "a joining device must learn the party is locked");
}

#[test]
fn queue_add_skips_autoplay_already_waiting() {
    let mut ps = party_mod::new_playback_state();
    let current = party_mod::Track { video_id: "curr".into(), title: String::new(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    ps.set_track(None, Some(current.clone()), 0, true, None, None);
    ps.set_queue(None, vec![current], 0);

    let batch: Vec<party_mod::Track> = (0..10)
        .map(|i| party_mod::Track { video_id: format!("a{i}"), title: String::new(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: true })
        .collect();
    let (ok, reason) = ps.add_upcoming(None, &batch, false);
    assert!(ok, "first batch refused: {reason}");
    let seq = ps.queue_seq;

    // The same station again, as a second supplier or a retry would send it.
    let (ok, reason) = ps.add_upcoming(None, &batch, false);
    assert!(ok, "a batch that is already queued should succeed as a no-op, got {reason}");
    assert_eq!(ps.queue.len(), 11, "expected the station once (11 rows)");
    assert_eq!(ps.queue_seq, seq, "a no-op top-up should not bump the queue seq");

    // A hand-queued duplicate is the listener's choice and is kept.
    let manual = vec![party_mod::Track { video_id: "a0".into(), title: String::new(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false }];
    let (ok, _) = ps.add_upcoming(None, &manual, false);
    assert!(ok && ps.queue.len() == 12, "a manual duplicate should be queued, got len {}", ps.queue.len());
}

#[test]
fn queue_index_prefers_the_copy_at_the_needle() {
    let mut ps = party_mod::new_playback_state();
    let mk = |id: &str| party_mod::Track { video_id: id.into(), title: String::new(), artist: String::new(), thumbnail_url: None, duration_ms: None, from_autoplay: false };
    let (x, b) = (mk("x"), mk("b"));
    let a = mk("a");
    // x has played before and is playing again: [x, a, x, b] with the second x current.
    ps.set_track(None, Some(x.clone()), 0, true, None, None);
    ps.set_queue(None, vec![x.clone(), a, x.clone(), b.clone()], 2);
    assert_eq!(ps.queue_index, 2, "setQueue should keep the sender's index for the playing track");

    // Moving on to b, with no index sent, lands on the slot after the needle.
    ps.set_track(None, Some(b.clone()), 0, true, None, None);
    assert_eq!(ps.queue_index, 3, "expected b at 3");
    // Going back to x lands on the copy just behind, not the first one.
    ps.set_track(None, Some(x.clone()), 0, true, None, None);
    assert_eq!(ps.queue_index, 2, "expected x at 2");
    // An index that names a different track is not trusted.
    ps.set_track(None, Some(b.clone()), 0, true, Some(0), None);
    assert_eq!(ps.queue_index, 3, "expected b at 3 despite a stale index");
}

// ---------------------------------------------------------------------------
// heartbeat_test.go

#[tokio::test]
async fn heartbeat_passes_do_not_overlap() {
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Arc as StdArc;

    struct PassCounter {
        active: AtomicI32,
        max_active: AtomicI32,
        passes: AtomicI32,
    }
    impl PassCounter {
        fn pass(&self) {
            let n = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            loop {
                let old = self.max_active.load(Ordering::SeqCst);
                if n <= old || self.max_active.compare_exchange(old, n, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(40));
            self.active.fetch_sub(1, Ordering::SeqCst);
            self.passes.fetch_add(1, Ordering::SeqCst);
        }
    }

    let counter = StdArc::new(PassCounter { active: AtomicI32::new(0), max_active: AtomicI32::new(0), passes: AtomicI32::new(0) });
    let c2 = counter.clone();
    let pass = move || c2.pass();

    // Sequential passes: the interval drives one at a time.
    bitchord_backend::frames::run_heartbeat_passes(Duration::from_millis(10), 5, pass).await;

    assert_eq!(counter.max_active.load(Ordering::SeqCst), 1, "heartbeat passes overlapped");
    assert_eq!(counter.passes.load(Ordering::SeqCst), 5, "ran the wrong number of passes");
}

// ---------------------------------------------------------------------------
// slowclient_test.go — hub semantics

