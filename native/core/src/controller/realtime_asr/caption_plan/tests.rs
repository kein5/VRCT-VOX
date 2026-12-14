use super::*;

#[test]
fn validation_precedes_acquisition() {
    fn reject(change: impl FnOnce(&mut Plan), reason: Failure) {
        let mut runtime = Runtime::default();
        change(&mut runtime.plan);
        assert_eq!(runtime.start(Captions, |_| panic!("opened"), |_| panic!("closed")), Err(reason));
        assert!(runtime.users.is_empty());
    }
    reject(
        |p| {
            p.dependencies.insert(SpeechCpp, Some(Recognition));
        },
        Failure::Cycle,
    );
    reject(
        |p| {
            p.inputs.insert(Mic, Some(Recognize));
        },
        Failure::Cycle,
    );
    reject(
        |p| {
            p.dependencies.remove(&SpeechCpp);
        },
        Failure::Missing,
    );
    reject(
        |p| {
            p.inputs.insert(Captions, Some(Mic));
        },
        Failure::PortMismatch,
    );
    reject(|p| p.mic_allowed = false, Failure::Denied);
    reject(|p| p.registered_revision += 1, Failure::Incompatible);
}

#[test]
fn failed_start_unwinds_only_its_own_acquisitions() {
    let mut runtime = Runtime::default();
    let mut opened = Vec::new();
    let mut closed = Vec::new();
    let failure = runtime.start(
        Captions,
        |r| {
            if r == Connect(Mic) {
                return Err(Failure::Start(Mic));
            }
            opened.push(r);
            Ok(())
        },
        |r| closed.push(r),
    );
    assert_eq!(failure, Err(Failure::Start(Mic)));
    assert_eq!(opened, [Prepare(CaptionView), Prepare(SpeechCpp), Prepare(Recognition), Connect(Captions), Connect(Recognize)]);
    assert!(closed.into_iter().eq(opened.into_iter().rev()));
    assert!(runtime.users.is_empty() && runtime.leases.is_empty());

    runtime.start(FinalText, |_| Ok(()), |_| unreachable!()).unwrap();
    let before = runtime.users.clone();
    let mut released = Vec::new();
    let failure = runtime.start(
        Captions,
        |r| match r {
            Prepare(CaptionView) => Ok(()),
            Connect(Captions) => Err(Failure::Start(Captions)),
            _ => panic!("reopened {r:?}"),
        },
        |r| released.push(r),
    );
    assert_eq!(failure, Err(Failure::Start(Captions)));
    assert_eq!(released, [Prepare(CaptionView)]);
    assert_eq!(runtime.users, before);
    let mut last = Vec::new();
    runtime.stop(FinalText, |r| last.push(r));
    assert_eq!(
        last,
        [Connect(Mic), Connect(Recognize), Connect(FinalText), Prepare(Recognition), Prepare(SpeechCpp), Prepare(TextConsumer)]
    );
    assert!(runtime.users.is_empty());
}

#[test]
fn an_old_ticket_cannot_follow_a_new_lease() {
    let mut runtime = Runtime::default();
    runtime.start(Captions, |_| Ok(()), |_| unreachable!()).unwrap();
    let old = runtime.ticket(Captions);
    runtime.stop(Captions, |_| {});
    runtime.start(Captions, |_| Ok(()), |_| unreachable!()).unwrap();
    assert_eq!(old.strong_count(), 0);
    assert_eq!(runtime.ticket(Captions).strong_count(), 1);
}

#[test]
fn revoking_the_caption_provider_leaves_the_shared_input_until_the_last_lease() {
    let mut runtime = Runtime::default();
    for sink in [Captions, FinalText] {
        runtime.start(sink, |_| Ok(()), |_| unreachable!()).unwrap();
    }
    let mut closed = Vec::new();
    runtime.revoke(CaptionView, |r| closed.push(r));
    assert_eq!(closed, [Connect(Captions), Prepare(CaptionView)]);
    assert_eq!(runtime.start(Captions, |_| panic!("opened"), |_| unreachable!()), Err(Failure::Missing));
    assert_eq!(runtime.users[&Connect(Mic)], 1);
    runtime.revoke(SpeechCpp, |r| closed.push(r));
    assert_eq!(closed.iter().filter(|&&r| r == Connect(Mic)).count(), 1);
    assert!(runtime.users.is_empty() && runtime.leases.is_empty());
}
