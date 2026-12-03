use super::*;

#[tokio::test]
async fn lost_feedback_ack_waits_for_native_repause_and_preserves_final_delivery() {
    let f = Fixture::new().await;
    let wait = f.prepare().await;
    let job = f.feedback_job(&wait, "one-member").await;
    let delivery = f.alert(&job).await;
    goal_wait::progress(&f.store, &wait).await.unwrap();

    // The real adapter sends to the fixture Desktop. It records the message
    // in its chat and drops the socket before returning the transport ACK.
    f.activity.lock().unwrap()["send_mode"] = json!("lose_ack");
    f.deliver(f.store.claim().await.unwrap().unwrap()).await;
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    let attempts = f.store.attempts(delivery.clone(), 0, 10).await.unwrap();
    assert_eq!(attempts["attempts"][0]["outcome"], "receipt_unknown");

    // Make the retry due before the reporting Agent has confirmed its pause.
    f.store.retry_delivery(delivery.clone()).await.unwrap();
    let reopened = Store::new(f.store.config.clone());
    reopened.init().await.unwrap();
    assert!(reopened.claim().await.unwrap().is_none());
    f.finish(&job).await;
    goal_wait::progress(&reopened, &wait).await.unwrap();
    assert!(reopened.claim().await.unwrap().is_none());

    let confirmed = f.pause_and_confirm(&wait).await;
    assert_eq!(confirmed["status"], "waiting");
    assert_eq!(confirmed["notification_accepted"], false);
    let outbox = reopened.deliveries(None, 0, 20).await.unwrap();
    let feedback = outbox["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == delivery)
        .unwrap();
    assert_eq!(feedback["status"], "cancelled");
    assert_eq!(feedback["failure_kind"], "feedback_handled");
    assert_eq!(attempts, reopened.attempts(delivery, 0, 10).await.unwrap());

    {
        let mut activity = f.activity.lock().unwrap();
        activity["send_mode"] = Value::Null;
        activity["disconnect_read"] = json!(true);
    }
    // Simulate a transient failure while checking whether the original host
    // turn has ended. The worker must retain the final delivery and defer
    // restoration until it can read the owning host again.
    goal_wait::progress(&reopened, &wait).await.unwrap();
    let state = f.state(&wait).await;
    assert_eq!(state["status"], "waiting", "{state}");
    assert_eq!(
        state["attempts"],
        confirmed["attempts"].as_i64().unwrap() + 1
    );
    assert_eq!(state["diagnostics"]["delivery"]["status"], "pending");
    assert!(reopened.claim().await.unwrap().is_none());
    assert_eq!(f.mutations().len(), 1);
    f.activity.lock().unwrap()["disconnect_read"] = Value::Null;

    let ready = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            goal_wait::tick(&reopened).await.unwrap();
            let state = f.state(&wait).await;
            match state["status"].as_str() {
                Some("resumed") => break state,
                Some("waiting") => tokio::time::sleep(Duration::from_millis(40)).await,
                _ => panic!("final handoff stopped before notification: {state}"),
            }
        }
    })
    .await;
    let resumed = match ready {
        Ok(state) => state,
        Err(_) => panic!("final handoff did not resume: {}", f.state(&wait).await),
    };
    let final_claim =
        reopened.claim().await.unwrap().unwrap_or_else(|| {
            panic!("final delivery was not claimable after restoration: {resumed}")
        });
    assert_eq!(
        final_claim.delivery.id,
        state["diagnostics"]["delivery"]["delivery_id"]
            .as_str()
            .unwrap()
    );
    assert_eq!(final_claim.event["goal_wait_phase"], "completion");
    assert_eq!(
        final_claim.event["results"][0]["run_id"],
        job["job"]["run_id"]
    );
    f.deliver(final_claim).await;
    assert_eq!(f.state(&wait).await["notification_accepted"], true);
    assert_eq!(f.messages.lock().unwrap().len(), 2);
    assert_eq!(f.mutations().len(), 2);
    assert_eq!(reopened.list(0, 20).await.unwrap().len(), 1);
}

#[tokio::test]
async fn legacy_feedback_retry_cannot_start_another_cycle_after_confirmed_repause() {
    let f = Fixture::new().await;
    let wait = f.prepare().await;
    let mut spec = f.spec("legacy");
    spec.command = CommandSpec::Exec {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "echo started >> launches; while [ ! -f finish ]; do sleep 0.1; done".into(),
        ],
    };
    spec.timeout_seconds = Some(30);
    let job = ipc::dispatch(
        &f.store,
        Request::StartGoal {
            spec,
            goal_wait_id: wait.clone(),
        },
    )
    .await
    .unwrap();
    f.pause_and_confirm(&wait).await;
    let handled = f.alert(&job).await;
    goal_wait::progress(&f.store, &wait).await.unwrap();
    f.activity.lock().unwrap()["send_mode"] = json!("lose_ack");
    f.deliver(f.store.claim().await.unwrap().unwrap()).await;
    let confirmed = f.pause_and_confirm(&wait).await;
    let delivery = handled.clone();
    let legacy_wait = wait.clone();
    // Older profiles cleared the cycle's IDs but retained its revision-fenced
    // native re-pause audit and a retryable delivery with the original ID.
    f.store
        .call(move |db| {
            db.execute("UPDATE goal_waits SET feedback_event=NULL WHERE id=?", [legacy_wait])?;
            db.execute(
                "UPDATE delivery_attempts SET outcome='retry_wait', error='Desktop sequence deadline exceeded (3s)' WHERE delivery_id=?",
                [&delivery],
            )?;
            db.execute(
                "UPDATE deliveries SET status='retry_wait', next_at=0, failure_kind='temporary',
                    last_error='Desktop sequence deadline exceeded (3s)' WHERE id=?",
                [delivery],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    f.allow_next_feedback(&wait).await;
    f.activity.lock().unwrap()["send_mode"] = Value::Null;
    let _daemon = f.daemon().await;
    let outbox = f.store.deliveries(None, 0, 20).await.unwrap();
    let feedback = outbox["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == handled)
        .unwrap();
    assert_eq!(feedback["failure_kind"], "feedback_handled");
    goal_wait::progress(&f.store, &wait).await.unwrap();
    assert_eq!(f.state(&wait).await["revision"], confirmed["revision"]);
    assert_eq!(f.mutations().len(), 1);
    std::fs::write(f.dir.path().join("finish"), "").unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while f.state(&wait).await["notification_accepted"] != true {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.dir.path().join("launches")).unwrap(),
        "started\n"
    );
    assert_eq!(f.state(&wait).await["feedback_count"], 1);
    assert_eq!(f.messages.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn rejected_feedback_retries_but_an_abandoned_lease_waits_for_the_owner() {
    let f = Fixture::new().await;
    let wait = f.prepare().await;
    let job = f.feedback_job(&wait, "lease").await;
    let delivery = f.alert(&job).await;
    goal_wait::progress(&f.store, &wait).await.unwrap();
    f.activity.lock().unwrap()["send_mode"] = json!("reject");
    f.deliver(f.store.claim().await.unwrap().unwrap()).await;
    let rejected = f.state(&wait).await;
    assert_eq!(rejected["diagnostics"]["delivery"]["status"], "retry_wait");
    f.store.retry_delivery(delivery.clone()).await.unwrap();
    let second = f.store.claim().await.unwrap().unwrap();
    assert_eq!(second.delivery.id, delivery);

    // Desktop accepts the retry but the dispatcher exits before settling it.
    f.activity.lock().unwrap()["send_mode"] = Value::Null;
    agent_job_relay::adapters::deliver(&f.store.config, &second)
        .await
        .unwrap();
    let token = second.token.clone();
    f.store
        .call(move |db| {
            db.execute("UPDATE deliveries SET lease_until=0 WHERE token=?", [token])?;
            Ok(())
        })
        .await
        .unwrap();
    let reopened = Store::new(f.store.config.clone());
    assert!(reopened.claim().await.unwrap().is_none());
    f.pause_and_confirm(&wait).await;
    assert!(
        !reopened
            .complete_claim(second, Ok("accepted_by_host"))
            .await
            .unwrap()
    );
    let history = reopened.attempts(delivery, 0, 10).await.unwrap();
    assert_eq!(history["attempts"][0]["outcome"], "retry_wait");
    assert_eq!(history["attempts"][1]["outcome"], "lease_expired");
    assert_eq!(f.state(&wait).await["notification_accepted"], false);
}
