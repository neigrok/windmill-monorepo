use super::*;

#[test]
fn split_utf8_crlf_multiline_data_and_comments_parse_at_every_boundary() {
    let bytes = b": heartbeat\r\n\r\nevent: ping\r\ndata: {\"type\":\r\ndata: \"ping\",\"text\":\"\xe2\x82\xac\"}\r\n\r\n";
    for boundary in 0..bytes.len() {
        let mut stream = EventStream::default();
        let mut events = stream.push(&bytes[..boundary]).unwrap();
        events.extend(stream.push(&bytes[boundary..]).unwrap());
        assert_eq!(
            events,
            vec![Frame::Event(json!({"type":"ping","text":"€"}))]
        );
    }
}

#[test]
fn frames_with_either_separator_parse_the_same_however_their_bytes_are_split_into_chunks() {
    let bytes = b"event: ping\r\ndata: {\"type\":\"ping\",\"n\":1}\r\n\r\ndata: {\"type\":\"ping\",\"n\":2}\n\n: heartbeat\r\n\r\nevent: ping\ndata: {\"type\":\"ping\",\"n\":3}\n\r\n\r\ndata: {\"type\":\"ping\",\"n\":4}\r\n\ndata: {\"type\":\"ping\",\"n\":5}\n\ndata: {\"type\":\"ping\",\"n\":6}\r\n";
    let expected: Vec<_> = (1..=5)
        .map(|n| Frame::Event(json!({"type":"ping","n":n})))
        .collect();
    let parse = |chunks: &[&[u8]]| {
        let mut stream = EventStream::default();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(stream.push(chunk).unwrap());
        }
        events
    };
    for first in 0..=bytes.len() {
        for second in first..=bytes.len() {
            assert_eq!(
                parse(&[&bytes[..first], &bytes[first..second], &bytes[second..]]),
                expected,
                "split at {first} and {second}"
            );
        }
    }
    let one_byte_each: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(parse(&one_byte_each), expected);
}

#[test]
fn a_frame_of_max_provider_frame_bytes_parses_and_one_byte_more_fails_whether_it_arrives_whole_or_in_pieces()
 {
    let opening = b"data: {\"type\":\"ping\",\"pad\":\"";
    let pad = |length: usize| "a".repeat(length - opening.len() - 2);
    let content = |length: usize| [opening, pad(length).as_bytes(), b"\"}"].concat();
    let frame = |length: usize| [content(length), b"\n\n".to_vec()].concat();
    let push = |bytes: &[u8], piece: usize| {
        let mut stream = EventStream::default();
        let mut events = Vec::new();
        for chunk in bytes.chunks(piece) {
            events.extend(stream.push(chunk)?);
        }
        Ok::<_, ProviderFailure>(events)
    };
    for piece in [MAX_PROVIDER_FRAME + 4, 64 * 1024, 4096] {
        assert_eq!(
            push(&frame(MAX_PROVIDER_FRAME), piece).unwrap(),
            vec![Frame::Event(
                json!({"type":"ping","pad":pad(MAX_PROVIDER_FRAME)})
            )],
            "pieces of {piece} bytes"
        );
        assert!(
            push(&frame(MAX_PROVIDER_FRAME + 1), piece).is_err(),
            "pieces of {piece} bytes"
        );
    }
    for separator in [&b"\n\n"[..], b"\r\n\r\n"] {
        let followed = |length: usize| {
            [
                &content(length)[..],
                separator,
                b"data: {\"type\":\"ping\"}",
                separator,
            ]
            .concat()
        };
        let (legal, too_long) = (
            followed(MAX_PROVIDER_FRAME),
            followed(MAX_PROVIDER_FRAME + 1),
        );
        for cut in MAX_PROVIDER_FRAME - 5..=MAX_PROVIDER_FRAME + 8 {
            let mut stream = EventStream::default();
            let parsed = stream.push(&legal[..cut]).and_then(|mut events| {
                events.extend(stream.push(&legal[cut..])?);
                Ok(events)
            });
            assert_eq!(
                parsed.ok(),
                Some(vec![
                    Frame::Event(json!({"type":"ping","pad":pad(MAX_PROVIDER_FRAME)})),
                    Frame::Event(json!({"type":"ping"}))
                ]),
                "a frame of the bound cut {cut} bytes in, separated by {separator:?}"
            );
            let mut stream = EventStream::default();
            let first = stream.push(&too_long[..cut]);
            assert_eq!(
                first.is_err(),
                cut > MAX_PROVIDER_FRAME,
                "a frame one byte past the bound cut {cut} bytes in, separated by {separator:?}"
            );
            if first.is_ok() {
                assert!(
                    stream.push(&too_long[cut..]).is_err(),
                    "a frame one byte past the bound cut {cut} bytes in, separated by {separator:?}"
                );
            }
        }
    }
    let mut stream = EventStream::default();
    assert_eq!(
        stream
            .push(&frame(MAX_PROVIDER_FRAME)[..MAX_PROVIDER_FRAME])
            .unwrap(),
        Vec::<Frame>::new(),
        "an unended frame of the bound is kept"
    );
    assert!(
        stream.push(b" ").is_err(),
        "an unended frame one byte past the bound"
    );
}

#[test]
fn a_chunk_of_ten_thousand_frames_parses_in_time_linear_in_its_frames() {
    let frames = 10_000;
    let chunk = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"a few words\"}}\n\n".repeat(frames);
    let started = std::time::Instant::now();
    let events = EventStream::default().push(chunk.as_bytes()).unwrap();
    let parsed = started.elapsed();
    assert_eq!(
        events,
        vec![
            Frame::Event(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"a few words"}})
            );
            frames
        ]
    );
    assert!(
        parsed < Duration::from_secs(2),
        "{frames} frames in one chunk took {parsed:?}; a parser that scans the rest of its chunk for each frame takes over ten seconds"
    );
}

#[test]
fn a_frame_nested_past_a_tool_inputs_depth_is_not_parsed_and_holds_a_tool_input_only_when_it_starts_a_tool_use_block()
 {
    let input = |levels: usize| {
        format!(
            "{}{{\"[[{{\\\"\":0}}{}",
            "{\"a\":".repeat(levels - 1),
            "}".repeat(levels - 1)
        )
    };
    let tool_use = |input: String| {
        format!(
            "{{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"lookup\",\"input\":{input}}}}}"
        )
    };
    let nested = |levels: usize| format!("{}0{}", "[".repeat(levels), "]".repeat(levels));
    let deepest = ToolCall::MAX_INPUT_DEPTH;
    let cases = [
        (
            "a tool's input at its bound",
            Some("content_block_start"),
            tool_use(input(deepest)),
            None,
        ),
        (
            "a tool's input a level past it",
            Some("content_block_start"),
            tool_use(input(deepest + 1)),
            Some(true),
        ),
        (
            "a tool's input past serde's recursion limit",
            Some("content_block_start"),
            tool_use(input(200)),
            Some(true),
        ),
        (
            "a tool's start without its event name",
            None,
            tool_use(input(200)),
            Some(false),
        ),
        (
            "a text block's start",
            Some("content_block_start"),
            format!(
                "{{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{{\"type\":\"text\",\"text\":\"\",\"pad\":{}}}}}",
                nested(200)
            ),
            Some(false),
        ),
        (
            "a tool's input delta",
            Some("content_block_delta"),
            format!(
                "{{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"input_json_delta\",\"partial_json\":\"{{}}\",\"pad\":{}}}}}",
                nested(deepest + 1)
            ),
            Some(false),
        ),
        (
            "a ping at the bound",
            Some("ping"),
            format!("{{\"type\":\"ping\",\"pad\":{}}}", nested(deepest + 1)),
            None,
        ),
        (
            "a ping a level past it",
            Some("ping"),
            format!("{{\"type\":\"ping\",\"pad\":{}}}", nested(deepest + 2)),
            Some(false),
        ),
        (
            "an error",
            Some("error"),
            format!(
                "{{\"type\":\"error\",\"error\":{{\"type\":\"overloaded_error\",\"message\":\"Overloaded\",\"details\":{}}}}}",
                nested(deepest + 1)
            ),
            Some(false),
        ),
    ];
    let read = cases.each_ref().map(|(case, name, data, _)| {
        let named = name.map_or_else(String::new, |name| format!("event: {name}\n"));
        let frames = EventStream::default()
            .push(format!("{named}data: {data}\n\ndata: {{\"type\":\"ping\"}}\n\n").as_bytes())
            .unwrap();
        (*case, frames)
    });
    assert_eq!(
        read,
        cases.map(|(case, _, data, too_deep)| (
            case,
            vec![
                too_deep.map_or_else(
                    || Frame::Event(serde_json::from_str(&data).unwrap()),
                    |tool_input| Frame::TooDeep { tool_input }
                ),
                Frame::Event(json!({"type":"ping"})),
            ]
        ))
    );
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

#[tokio::test(start_paused = true)]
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

#[tokio::test(start_paused = true)]
async fn counts_arriving_faster_than_the_pace_take_turns_a_pace_apart_with_room_to_answer_or_are_turned_away_at_once()
 {
    let start = Instant::now();
    let door = std::sync::Arc::new(CountDoor::new(start));
    let mut counts = Vec::new();
    for index in 0..1_000u32 {
        let arrives = start + Duration::from_millis(10) * index;
        tokio::time::sleep_until(arrives).await;
        let door = door.clone();
        counts.push(tokio::spawn(async move {
            let deadline = arrives + COUNT_DEADLINE;
            let place = door.enter(&format!("installation:{index}"), arrives, deadline)?;
            Ok::<_, CountFallback>(
                place
                    .turn(deadline)
                    .await
                    .map(|()| (door.line().next - COUNT_PACE, deadline)),
            )
        }));
    }
    let mut turns = Vec::new();
    let mut turned_away = Vec::new();
    for count in counts {
        match count.await.unwrap() {
            Ok(turn) => turns.push(turn),
            Err(fallback) => turned_away.push(fallback),
        }
    }
    println!(
        "{} took a turn, {} were turned away",
        turns.len(),
        turned_away.len()
    );
    assert!(!turned_away.is_empty());
    assert!(
        turned_away
            .iter()
            .all(|fallback| *fallback == CountFallback::Paced),
        "what the line cannot serve is turned away paced when it arrives"
    );
    let turns: Vec<_> = turns
        .into_iter()
        .map(|turn| turn.expect("a count let into the line takes its turn"))
        .collect();
    assert!(
        turns
            .iter()
            .all(|(opened, deadline)| *opened + COUNT_ROOM <= *deadline),
        "every turn leaves the answer its room before the deadline"
    );
    let mut opened: Vec<_> = turns.into_iter().map(|(opened, _)| opened).collect();
    opened.sort();
    assert!(
        opened
            .windows(2)
            .all(|pair| pair[1] - pair[0] >= COUNT_PACE),
        "turns open a pace apart"
    );
}

#[tokio::test(start_paused = true)]
async fn a_hold_that_leaves_room_before_the_deadline_opens_the_next_turn_when_it_ends() {
    let start = Instant::now();
    let door = CountDoor::new(start);
    let deadline = start + COUNT_DEADLINE;
    let ends = start + Duration::from_secs(1);
    door.close(ends);
    let place = door.enter("account:a", start, deadline).unwrap();
    assert_eq!(place.turn(deadline).await, Ok(()));
    assert_eq!(
        door.line().next - COUNT_PACE,
        ends,
        "the turn opened when the hold ended"
    );
}

#[tokio::test(start_paused = true)]
async fn a_hold_that_begins_while_counts_wait_stops_every_one_of_them_within_a_pace() {
    let start = Instant::now();
    let door = CountDoor::new(start);
    let deadline = start + COUNT_DEADLINE;
    let places: Vec<_> = (0..100)
        .map(|index| {
            door.enter(&format!("installation:{index}"), start, deadline)
                .unwrap()
        })
        .collect();
    let begins = start + COUNT_PACE * 10 + COUNT_PACE / 2;
    let (turns, ()) = tokio::join!(
        futures_util::future::join_all(
            places
                .into_iter()
                .map(|place| async { (place.turn(deadline).await, Instant::now()) })
        ),
        async {
            tokio::time::sleep_until(begins).await;
            door.close(start + Duration::from_secs(30));
        }
    );
    assert_eq!(
        turns
            .iter()
            .filter(|(turn, at)| *turn == Ok(()) && *at < begins)
            .count(),
        11,
        "the turns that opened before the hold"
    );
    assert!(
        turns[11..].iter().all(
            |(turn, at)| *turn == Err(CountFallback::RateLimited) && *at <= begins + COUNT_PACE
        ),
        "the hold stops the rest of the line within a pace, long before their last start"
    );
    assert!(door.line().waiting.is_empty());
}

#[tokio::test(start_paused = true)]
async fn counts_dropped_before_their_turn_leave_the_next_count_no_wait() {
    let start = Instant::now();
    let door = CountDoor::new(start);
    let deadline = start + COUNT_DEADLINE;
    let first = door.enter("account:first", start, deadline).unwrap();
    assert_eq!(first.turn(deadline).await, Ok(()));
    let mut dropped: Vec<_> = (0..119)
        .map(|index| {
            Box::pin(
                door.enter(&format!("installation:{index}"), start, deadline)
                    .unwrap()
                    .turn(deadline),
            )
        })
        .collect();
    for turn in &mut dropped {
        assert!(futures_util::poll!(turn.as_mut()).is_pending());
    }
    drop(dropped);
    assert!(door.line().waiting.is_empty(), "every place is given back");
    let next = door.enter("account:next", start, deadline).unwrap();
    assert_eq!(next.turn(deadline).await, Ok(()));
    assert_eq!(
        door.line().next - COUNT_PACE,
        start + COUNT_PACE,
        "the next count's turn opened a pace after the first, as if the dropped ones never came"
    );
}
