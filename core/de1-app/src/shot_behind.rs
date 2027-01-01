//! The shot behind the graph ([`de1_domain::shot_behind`]): which one to
//! draw now.
//!
//! The core can't read the history, so the shell looks the two shots up for
//! the next shot's coffee and profile ([`CremaCore::next_shot_pair`]) and
//! hands them in before the shot ([`CremaCore::set_shots_behind`]). A shot
//! keeps both as it starts, so the choice can change during it, and the last
//! shot isn't the one just saved.

use de1_domain::{BehindShot, BehindShots, GraphBehind, ShotPair, profile_id_of_shot};

use de1_history::change::ChangeSet;

use crate::CremaCore;

/// The shots looked up, and the ones the last shot started with.
#[derive(Debug, Default)]
pub(crate) struct ShotsBehind {
    next: Option<(ShotPair, BehindShots)>,
    shot: BehindShots,
}

impl CremaCore {
    /// The coffee and profile of the next shot: the bag selected, and the
    /// profile the core will brew, a recipe's pending step included. `None`
    /// when the profile has no id or is a pour-over, and then nothing is drawn. When it
    /// changes, look its shots up and hand them in.
    #[must_use]
    pub fn next_shot_pair(&self) -> Option<ShotPair> {
        let next = self
            .profile_sync
            .desired_profile()
            .map(|(profile, _)| self.next_shot_profile(profile));
        ShotPair::of(next.as_ref(), &self.user_session.shot_selections)
    }

    /// The shots the history has for `pair`. During a shot they are the next
    /// one's.
    pub fn set_shots_behind(&mut self, pair: ShotPair, shots: BehindShots) {
        self.user_session.behind.next = Some((pair, shots));
    }

    /// The history changed: the next shot's ones the change may have made
    /// wrong go at once, so a shot that starts before they are looked up again
    /// has nothing behind it. `None`: anything may have changed. A running or
    /// shown shot keeps its own. Look them up again after it, and drop an
    /// answer asked for before it. `true` when one went.
    ///
    /// A note, a rating or another shot's save takes none away.
    pub fn shots_behind_changed(&mut self, change: Option<&ChangeSet>) -> bool {
        let Some((_, shots)) = &mut self.user_session.behind.next else {
            return false;
        };
        let was = (shots.marked.is_some(), shots.last.is_some());
        if let Some(c) = change {
            let moved = c.kinds.set || c.kinds.facet;
            let no_rows = c.upserted.is_empty() && c.deleted.is_empty();
            // The live bags: which shots are the same coffee.
            let bags = no_rows && c.kinds.facet;
            // An edit of a marked shot says marks too: only one that moved a
            // pin, a coffee or a row can have moved the mark.
            let marks = c.kinds.marks && (moved || no_rows);
            let gone = |s: &BehindShot| {
                bags || c.deleted.contains(&s.id) || (moved && c.upserted.contains(&s.id))
            };
            shots.marked.take_if(|s| marks || gone(s));
            shots.last.take_if(|s| gone(s));
        } else {
            *shots = BehindShots::default();
        }
        was != (shots.marked.is_some(), shots.last.is_some())
    }

    /// [`Self::set_shots_behind`] over JSON.
    ///
    /// # Errors
    /// The JSON error string on malformed input.
    pub fn set_shots_behind_json(
        &mut self,
        pair_json: &str,
        shots_json: &str,
    ) -> Result<(), String> {
        let pair = serde_json::from_str(pair_json).map_err(|e| e.to_string())?;
        let shots = serde_json::from_str(shots_json).map_err(|e| e.to_string())?;
        self.set_shots_behind(pair, shots);
        Ok(())
    }

    /// The shot to draw behind the graph with the choice at `setting`.
    /// `shot_shown`: the graph still shows the last shot, not the ready
    /// state. While a shot runs, and while it is shown after, it is one the
    /// shot started with; else one for the next shot.
    #[must_use]
    pub fn graph_behind(&self, setting: GraphBehind, shot_shown: bool) -> Option<&BehindShot> {
        let behind = &self.user_session.behind;
        if shot_shown || self.shot_started.is_some() {
            return behind.shot.pick(setting);
        }
        let (pair, shots) = behind.next.as_ref()?;
        (self.next_shot_pair().as_ref() == Some(pair))
            .then(|| shots.pick(setting))
            .flatten()
    }

    /// A shot starts: it keeps the shots looked up, when they are for what it
    /// runs. Call it before the recipe moves on from its step.
    pub(crate) fn keep_shots_behind(&mut self) {
        let runs = self.next_shot_pair();
        self.user_session.behind.shot = match &self.user_session.behind.next {
            Some((pair, shots)) if runs.as_ref() == Some(pair) => shots.clone(),
            _ => BehindShots::default(),
        };
    }

    /// What the shot runs is known: the shots stay only if the shot is saved
    /// under their profile. A start at the group head before the upload runs
    /// the profile the machine had.
    pub(crate) fn check_shots_behind(&mut self) {
        let ran = profile_id_of_shot(
            self.shot_as_run.as_ref().map(|r| &r.profile),
            self.active_profile_title(),
            &self.user_session.shot_selections,
        );
        let next = self.user_session.behind.next.as_ref();
        if ran.as_deref() != next.map(|(pair, _)| pair.profile_id.as_str()) {
            self.user_session.behind.shot = BehindShots::default();
        }
    }
}
