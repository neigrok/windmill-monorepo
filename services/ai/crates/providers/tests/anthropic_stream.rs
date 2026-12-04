use super::*;

#[test]
fn split_utf8_crlf_multiline_data_and_comments_parse_at_every_boundary() {
    let bytes = b": heartbeat\r\n\r\nevent: ping\r\ndata: {\"type\":\r\ndata: \"ping\",\"text\":\"\xe2\x82\xac\"}\r\n\r\n";
    for boundary in 0..bytes.len() {
        let mut stream = EventStream::default();
        let mut events = stream.push(&bytes[..boundary]).unwrap();
        events.extend(stream.push(&bytes[boundary..]).unwrap());
        assert_eq!(events, vec![json!({"type":"ping","text":"€"})]);
    }
}

#[test]
fn wrong_event_name_and_oversized_frames_fail() {
    assert!(
        EventStream::default()
            .push(b"event: message_stop\ndata: {\"type\":\"ping\"}\n\n")
            .is_err()
    );
    assert!(
        EventStream::default()
            .push(&vec![b'a'; MAX_PROVIDER_FRAME + 1])
            .is_err()
    );
}

#[test]
fn cache_breakdown_must_reconcile_and_usage_must_exist() {
    assert_eq!(
        parse_usage(
            &json!({"input_tokens":1,"cache_creation_input_tokens":20,"cache_creation":{"ephemeral_5m_input_tokens":19,"ephemeral_1h_input_tokens":2}})
        ),
        None
    );
    assert_eq!(parse_usage(&Value::Null), None);
    assert_eq!(
        parse_usage(&json!({"input_tokens":1,"server_tool_use":{"web_search_requests":1}})),
        None
    );
    assert_eq!(
        parse_usage(
            &json!({"input_tokens":1,"cache_creation_input_tokens":20,"cache_read_input_tokens":8})
        ),
        Some(Usage {
            input_tokens: 1,
            cache_creation_input_tokens: 20,
            cache_read_input_tokens: 8,
            cache_creation_5m_input_tokens: 20,
            cache_creation_1h_input_tokens: 0,
            output_tokens: 0
        })
    );
}

#[test]
fn a_count_door_keeps_one_place_a_principal_and_turns_away_at_once_what_its_line_cannot_serve_with_room_to_answer()
 {
    let door = CountDoor::new(Instant::now());
    let now = Instant::now();
    let deadline = now + COUNT_DEADLINE;
    let first = door.enter("account:a", now, deadline);
    assert!(first.is_ok());
    assert_eq!(
        door.enter("account:a", now, deadline).err(),
        Some(CountFallback::Paced),
        "a principal already in line holds no second place"
    );
    let places: Vec<_> = (0..200)
        .map(|index| door.enter(&format!("installation:{index}"), now, deadline))
        .collect();
    let served = (COUNT_DEADLINE - COUNT_ROOM).as_micros() / COUNT_PACE.as_micros();
    assert_eq!(
        places.iter().filter(|place| place.is_ok()).count() as u128,
        served,
        "the last place starts its turn with COUNT_ROOM left before the deadline"
    );
    assert!(
        places[served as usize..]
            .iter()
            .all(|place| place.as_ref().err() == Some(&CountFallback::Paced))
    );
    drop(places);
    drop(first);
    assert!(door.line().waiting.is_empty(), "every place is given back");
    door.close(now + COUNT_DEADLINE - COUNT_ROOM + Duration::from_millis(1));
    assert_eq!(
        door.enter("account:a", now, deadline).err(),
        Some(CountFallback::RateLimited),
        "a hold that leaves no room before the deadline"
    );
    assert!(
        door.enter("account:a", now, deadline + Duration::from_millis(1))
            .is_ok()
    );
}

#[tokio::test]
async fn a_count_in_line_leaves_a_pace_after_the_last_and_a_hold_that_begins_while_it_waits_stops_it()
 {
    let door = CountDoor::new(Instant::now());
    let start = Instant::now();
    let deadline = start + COUNT_DEADLINE;
    let first = door.enter("account:a", start, deadline).unwrap();
    let second = door.enter("account:b", start, deadline).unwrap();
    let third = door.enter("account:c", start, deadline).unwrap();
    assert_eq!(first.turn(deadline).await, Ok(()));
    let left = door.line().next - COUNT_PACE;
    assert_eq!(second.turn(deadline).await, Ok(()));
    assert!(door.line().next - COUNT_PACE >= left + COUNT_PACE);
    door.close(Instant::now() + Duration::from_millis(100));
    let (third, ()) = tokio::join!(third.turn(deadline), async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        door.close(Instant::now() + COUNT_DEADLINE);
    });
    assert_eq!(third, Err(CountFallback::RateLimited));
    assert!(door.line().waiting.is_empty());
}
