use std::borrow::Cow;
use std::time::Duration;

use driftly_core::protocol::{MAX_HINT, MAX_NOTICE_SECONDS};
use smithay::output::Output;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::state::DriftWm;

const SHOWN: Duration = Duration::from_millis(2500);

pub(crate) fn notice_duration(seconds: Option<u32>) -> Result<Duration, String> {
    match seconds {
        None => Ok(SHOWN),
        Some(seconds) if (1..=MAX_NOTICE_SECONDS).contains(&seconds) => {
            Ok(Duration::from_secs(seconds.into()))
        }
        Some(_) => Err(format!(
            "a notice shows for 1 to {MAX_NOTICE_SECONDS} seconds"
        )),
    }
}

pub struct Notice {
    pub text: String,
    pub output: String,
    timer: RegistrationToken,
}

impl DriftWm {
    pub(crate) fn annotation_top_chip(&self, output: &Output) -> Option<Cow<'_, str>> {
        let annotations = &self.annotations;
        let notice = annotations
            .notice
            .as_ref()
            .filter(|notice| notice.output == output.name())
            .map(|notice| Cow::Borrowed(notice.text.as_str()));
        let mode = self.annotation_mode_chip().map(Cow::Owned);
        let hint = annotations
            .pick
            .as_ref()
            .filter(|_| !annotations.locked)
            .map(|pick| Cow::Borrowed(pick.pick.hint.as_str()));
        let text = match annotations.pick {
            Some(_) if annotations.mode.is_none() => hint,
            _ => notice.or(mode),
        };
        text.filter(|text| !text.is_empty())
    }

    pub(crate) fn annotation_notice(&mut self, text: &str) -> Result<(), String> {
        self.annotation_notice_for(text, None)
    }

    pub(crate) fn annotation_notice_for(
        &mut self,
        text: &str,
        seconds: Option<u32>,
    ) -> Result<(), String> {
        if text.is_empty() || text.chars().count() > MAX_HINT {
            return Err(format!("a notice is 1 to {MAX_HINT} characters"));
        }
        let shown = notice_duration(seconds)?;
        let output = self.active_output().ok_or("driftwm has no output")?.name();
        self.annotation_notice_clear();
        let timer = self
            .loop_handle
            .insert_source(Timer::from_duration(shown), |_, _, state: &mut DriftWm| {
                if state.annotations.notice.take().is_some() {
                    state.mark_all_dirty();
                }
                TimeoutAction::Drop
            })
            .map_err(|e| format!("cannot time the notice: {e}"))?;
        self.annotations.notice = Some(Notice {
            text: text.into(),
            output,
            timer,
        });
        self.mark_all_dirty();
        Ok(())
    }

    pub(crate) fn annotation_notice_clear(&mut self) {
        if let Some(old) = self.annotations.notice.take() {
            self.loop_handle.remove(old.timer);
        }
    }
}
