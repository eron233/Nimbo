/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// The trusted embedder's reply grants access; silence never does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Start,
    Body,
    Finish,
    Cancel,
    Allow,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Continue,
    Override,
    Allow,
    Reject,
}

#[derive(Default)]
pub(crate) struct Interception {
    started: bool,
}

impl Interception {
    pub(crate) fn consume(&mut self, reply: Reply) -> Outcome {
        match (self.started, reply) {
            (false, Reply::Start) => {
                self.started = true;
                Outcome::Continue
            },
            (true, Reply::Body) => Outcome::Continue,
            (true, Reply::Finish) => Outcome::Override,
            (false, Reply::Allow) => Outcome::Allow,
            _ => Outcome::Reject,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_cancelled_reply_never_authorizes_network() {
        for reply in [Reply::Closed, Reply::Cancel, Reply::Body, Reply::Finish] {
            assert_eq!(Interception::default().consume(reply), Outcome::Reject);
        }
    }

    #[test]
    fn only_explicit_allow_before_start_authorizes_network() {
        assert_eq!(Interception::default().consume(Reply::Allow), Outcome::Allow);
        for reply in [Reply::Allow, Reply::Start, Reply::Closed, Reply::Cancel] {
            let mut decision = Interception::default();
            assert_eq!(decision.consume(Reply::Start), Outcome::Continue);
            assert_eq!(decision.consume(reply), Outcome::Reject);
        }
    }

    #[test]
    fn complete_synthetic_response_is_not_a_network_authorization() {
        let mut decision = Interception::default();
        assert_eq!(decision.consume(Reply::Start), Outcome::Continue);
        assert_eq!(decision.consume(Reply::Body), Outcome::Continue);
        assert_eq!(decision.consume(Reply::Body), Outcome::Continue);
        assert_eq!(decision.consume(Reply::Finish), Outcome::Override);
        let mut empty = Interception::default();
        empty.consume(Reply::Start);
        assert_eq!(empty.consume(Reply::Finish), Outcome::Override);
    }
}
