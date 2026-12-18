//! Bridge the person's durable inbox to Abraxas's existing conversation queue.
use super::*;
use kaos_universe::attention::{self, Change, InputRequest, Priority};

impl Studio {
    pub(crate) fn attention_root(&self) -> PathBuf {
        self.root()
    }

    pub(crate) fn attention_context(&self) -> Value {
        json!({"multiverse":self.open.id,"universe":self.focus,"source":"Abraxas"})
    }

    pub(crate) fn resume_for_inbox_reply(&mut self) -> Result<(), String> {
        abraxas::pause_followups(&self.oracle_session_dir, false)?;
        self.oracle_paused = false;
        self.view_dirty = true;
        Ok(())
    }

    pub(super) fn retain_inbox_line(&mut self, line: &Line) {
        if line.from_user
            || line.text.trim().is_empty()
            || [
                "UPWARD MESSAGE",
                "Abraxas is reviewing ",
                "rite:",
                "Applying the next waiting plan",
                "Stopped. Automatic follow-ups",
                "Auto-accept kept its hands off",
            ]
            .iter()
            .any(|prefix| line.text.starts_with(prefix))
        {
            return;
        }
        // Prose is not evidence that a person must act. Questions, errors,
        // reports and progress stay in chat unless Abraxas explicitly posts
        // a qualified input request. A pending host approval is unambiguous.
        let Some(proposal) = &self.pending else {
            return;
        };
        if line.rite.is_some() {
            return;
        }
        let mut context = self.attention_context();
        context["posted_by"] = json!("approval");
        context["proposal_source"] = json!(proposal.source);
        let key = format!("proposal:{}", proposal.source);
        let reason = "This plan requires your approval under the current execution settings.";
        let request = InputRequest {
            kind: "review",
            title: "Review Abraxas's proposed plan",
            message: &line.text,
            priority: Priority::Normal,
            reason,
        };
        if let Err(error) = attention::post(&self.root(), &key, request, context) {
            self.notice = Some(format!("Could not retain the inbox request: {error}"));
        }
    }

    pub(super) fn finish_inbox_proposal(&mut self, source: &str) {
        let root = self.root();
        for item in attention::list(&root).into_iter().filter(|item| {
            item.kind == "review"
                && item.context["proposal_source"] == source
                && item.status != "done"
        }) {
            if let Err(error) = attention::change(&root, &item.id, Change::Done) {
                self.notice = Some(error);
            }
        }
    }

    pub(super) fn collect_attention_replies(&mut self) {
        if !self.voice {
            return;
        }
        let root = self.root();
        let ready = self
            .attention_reading
            .as_ref()
            .and_then(|read| read.try_recv().ok());
        let Some(items) = ready else {
            if self.attention_reading.is_none()
                && self.attention_checked.elapsed() >= Duration::from_millis(500)
            {
                self.attention_checked = Instant::now();
                let (send, receive) = channel();
                self.attention_reading = Some(receive);
                let wake = self.wake.clone();
                std::thread::spawn(move || {
                    let items = attention::list(&root)
                        .into_iter()
                        .filter(|item| item.replies.iter().any(|reply| reply["pending"] == true))
                        .collect();
                    let _ = send.send(items);
                    if let Some(wake) = wake {
                        wake.request_repaint();
                    }
                });
            }
            return;
        };
        self.attention_reading = None;
        for item in items {
            for (index, reply) in item
                .replies
                .iter()
                .enumerate()
                .filter(|(_, reply)| reply["pending"] == true)
            {
                let marker = format!("Inbox reply {}:{index}", item.id);
                let request = format!(
                    "[KAOS INBOX REPLY]\n{marker}\n{}",
                    item.reply_request(reply["text"].as_str().unwrap_or_default())
                );
                if !self
                    .queued
                    .iter()
                    .any(|queued| queued.message.contains(&marker))
                {
                    self.queue_message(request);
                }
                self.save_now();
                let saved: Value = kaos_core::write_behind::read(&root.join("cosmos.json"))
                    .ok()
                    .and_then(|text| serde_json::from_str(&text).ok())
                    .unwrap_or(Value::Null);
                let queued = saved["abraxasQueued"].as_array().is_some_and(|queue| {
                    queue.iter().any(|queued| {
                        queued["message"]
                            .as_str()
                            .is_some_and(|text| text.contains(&marker))
                    })
                });
                if queued {
                    if let Err(error) =
                        attention::change(&root, &item.id, Change::ReplyDelivered(index))
                    {
                        self.notice = Some(error);
                    }
                } else {
                    self.notice = Some("Could not save the reply queue. Your answer is retained in the Inbox and will be retried.".into());
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        store: PathBuf,
        studio: Studio,
    }
    impl Fixture {
        fn new(name: &str) -> Self {
            let store = std::env::temp_dir().join(format!(
                "kaos-person-inbox-{name}-{}-{}",
                std::process::id(),
                kaos_universe::stamp()
            ));
            std::fs::create_dir_all(&store).unwrap();
            let mut studio = Studio::open_in(store.clone());
            studio.oracle_session_dir = store.join("sessions");
            studio.hold_followups = true;
            Self { store, studio }
        }
        fn collect(&mut self) {
            self.studio.attention_checked = Instant::now() - Duration::from_secs(1);
            self.studio.collect_attention_replies();
            let until = Instant::now() + Duration::from_secs(3);
            while self.studio.attention_reading.is_some() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
                self.studio.collect_attention_replies();
            }
            assert!(self.studio.attention_reading.is_none());
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.store);
        }
    }

    #[test]
    fn inbox_does_not_promote_chat_questions_errors_or_progress_to_user_requests() {
        let mut f = Fixture::new("capture");
        f.studio
            .remember_line(true, "Please inspect the workspace".into());
        for text in [
            "Abraxas is reviewing Builder’s result.",
            "Which branch should I use?",
            "I need your help with the missing input.",
            "Abraxas could not complete the turn: timeout",
            "Blocked: the test failed. I will fix it.",
            "All checks passed.",
        ] {
            f.studio.remember_line(false, text.into());
        }
        assert!(attention::list(&f.studio.root()).is_empty());
        assert_eq!(
            f.studio.conversation.len(),
            7,
            "the evidence remains in chat"
        );
        let source = "(command \"test-god/0\" \"Continue\")";
        f.studio.pending = Some(Casting {
            source: source.into(),
            universe: "origin".into(),
            god: "test-god".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: vec![],
            steps: vec![],
        });
        f.studio
            .remember_line(false, "Please review this plan before it runs.".into());
        let items = attention::list(&f.studio.root());
        assert_eq!(items.len(), 1);
        assert!(items[0].needs_you());
        attention::change(&f.studio.root(), &items[0].id, Change::Done).unwrap();
        f.studio
            .remember_line(false, "The plan is still waiting.".into());
        assert_eq!(attention::list(&f.studio.root()).len(), 1);
        assert_eq!(
            attention::get(&f.studio.root(), &items[0].id)
                .unwrap()
                .status,
            "done"
        );
    }

    #[test]
    fn inbox_reply_is_saved_once_with_context_and_respects_later_stop() {
        let mut f = Fixture::new("reply");
        let root = f.studio.root();
        let item = attention::post(
            &root,
            "route",
            InputRequest {
                kind: "question",
                title: "Select route",
                message: "Which route?",
                priority: Priority::High,
                reason: "Only you can select the release target.",
            },
            json!({"god":"test-god"}),
        )
        .unwrap();
        attention::change(&root, &item.id, Change::Reply("Use the tested route")).unwrap();
        f.studio.resume_for_inbox_reply().unwrap();
        // Stop after Send must still hold the durable reply queue.
        f.studio.oracle_paused = true;
        abraxas::pause_followups(&f.studio.oracle_session_dir, true).unwrap();
        f.collect();
        f.collect();
        assert!(f.studio.oracle_paused);
        assert!(abraxas::followups_paused(&f.studio.oracle_session_dir));
        assert_eq!(f.studio.queued.len(), 1);
        let request = &f.studio.queued[0].message;
        assert!(request.starts_with("[KAOS INBOX REPLY]"));
        for text in ["test-god", "Which route?", "Use the tested route"] {
            assert!(request.contains(text), "missing {text}");
        }
        assert_eq!(
            attention::get(&root, &item.id).unwrap().replies[0]["pending"],
            false
        );
        let reopened = Studio::open_in(f.store.clone());
        assert_eq!(reopened.queued.len(), 1);
        assert_eq!(reopened.queued[0].message, *request);
    }

    #[test]
    fn inbox_review_finishes_when_its_matching_proposal_finishes() {
        let mut f = Fixture::new("review");
        let source = "(command \"test-god/0\" \"Continue\")";
        let item = attention::post(
            &f.studio.root(),
            "proposal",
            InputRequest {
                kind: "review",
                title: "Review plan",
                message: "Ready for your review.",
                priority: Priority::Normal,
                reason: "This action needs your approval.",
            },
            json!({"proposal_source":source}),
        )
        .unwrap();
        f.studio.finish_inbox_proposal("another proposal");
        assert!(attention::get(&f.studio.root(), &item.id)
            .unwrap()
            .needs_you());
        f.studio.finish_inbox_proposal(source);
        assert_eq!(
            attention::get(&f.studio.root(), &item.id).unwrap().status,
            "done"
        );
    }
}
