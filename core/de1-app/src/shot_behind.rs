//! The shot behind the graph ([`de1_domain::shot_behind`]): which one to
//! draw now.
//!
//! The core can't read the history, so the shell looks the two shots up for
//! the next shot's coffee and profile ([`CremaCore::next_shot_pair`]) and
//! hands them in before the shot ([`CremaCore::set_shots_behind`]). A shot
//! keeps both as it starts, so the choice can change during it, and the last
//! shot isn't the one just saved.

use de1_domain::{BehindShot, BehindShots, GraphBehind, ShotPair};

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
    /// when the profile has no id, and then nothing is drawn. When it
    /// changes, look its shots up and hand them in.
    #[must_use]
    pub fn next_shot_pair(&self) -> Option<ShotPair> {
        let next = self
            .profile_sync
            .desired_profile()
            .map(|(profile, _)| self.next_shot_profile(profile));
        ShotPair::of(
            next.as_ref().map(|p| (p.id.as_str(), p.name.as_str())),
            &self.user_session.shot_selections,
        )
    }

    /// The shots the history has for `pair`. During a shot they are the next
    /// one's.
    pub fn set_shots_behind(&mut self, pair: ShotPair, shots: BehindShots) {
        self.user_session.behind.next = Some((pair, shots));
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

    /// The machine runs another profile than the one that was next (a start
    /// at the group head before the upload): no earlier shot is its own.
    pub(crate) fn check_shots_behind(&mut self) {
        let ran = self.shot_as_run.as_ref().map(|r| r.profile.id.trim());
        let next = self.user_session.behind.next.as_ref();
        if let (Some(ran), Some((pair, _))) = (ran, next)
            && !ran.is_empty()
            && ran != pair.profile_id
        {
            self.user_session.behind.shot = BehindShots::default();
        }
    }
}
