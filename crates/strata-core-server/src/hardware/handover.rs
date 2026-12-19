//! Changer la source d'une sortie sans la couper (sender ST 2110, sortie SDI, destination NDI).
//!
//! La source d'une sortie en marche est hors de son identité : la changer ne relance ni la session
//! MTL, ni la carte, ni la source NDI. Le fil de la sortie relit sa source voulue ([`Target`]) et
//! la prend à la frontière d'image ([`Handover`]) :
//! - la sortie garde ce qu'elle envoyait (la dernière image de l'ancienne source, ou le noir)
//!   jusqu'à la première image de la nouvelle : elle est alors « en préchauffe » ;
//! - dès que la nouvelle source a une image, la sortie bascule, à l'image suivante ;
//! - au-delà de [`WARM_MAX`] sans image, elle bascule quand même (noir, puis la source dès
//!   qu'elle arrive) : une source qui ne vient pas ne laisse pas l'ancienne à l'antenne.
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Le plus long qu'une sortie garde son ancienne source en attendant la nouvelle.
pub const WARM_MAX: Duration = Duration::from_secs(30);

/// La source voulue d'une sortie en marche, partagée avec son fil. Hors de l'identité de la
/// sortie : deux plans qui ne diffèrent que par elle sont égaux (la sortie n'est pas relancée).
#[derive(Clone, Debug, Default)]
pub struct Target<T>(Arc<Mutex<T>>);

impl<T: Clone + PartialEq> Target<T> {
    pub fn new(t: T) -> Target<T> {
        Target(Arc::new(Mutex::new(t)))
    }

    pub fn get(&self) -> T {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Change la source voulue ; rend `true` si elle a changé.
    pub fn set(&self, t: T) -> bool {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *g == t {
            return false;
        }
        *g = t;
        true
    }
}

impl<T> PartialEq for Target<T> {
    fn eq(&self, _: &Target<T>) -> bool {
        true
    }
}

impl<T> Eq for Target<T> {}

/// La bascule d'une sortie d'une source à l'autre, dans son fil.
#[derive(Debug, Clone)]
pub struct Handover<T> {
    current: T,
    next: Option<(T, Instant)>,
}

impl<T: Clone + PartialEq> Handover<T> {
    pub fn new(t: T) -> Handover<T> {
        Handover { current: t, next: None }
    }

    /// La source à l'antenne.
    pub fn current(&self) -> &T {
        &self.current
    }

    /// La source attendue (préchauffe), s'il y en a une.
    pub fn pending(&self) -> Option<&T> {
        self.next.as_ref().map(|(t, _)| t)
    }

    /// La source voulue maintenant : une autre que celle à l'antenne est attendue (depuis `now`, ou
    /// depuis qu'elle l'est déjà) ; celle à l'antenne : plus rien n'est attendu.
    pub fn want(&mut self, t: &T, now: Instant) {
        if *t == self.current {
            self.next = None;
        } else if self.next.as_ref().is_none_or(|(n, _)| n != t) {
            self.next = Some((t.clone(), now));
        }
    }

    /// `ready` : la source attendue a sa première image. Rend `true` quand la sortie bascule (la
    /// source attendue est alors celle à l'antenne).
    pub fn settle(&mut self, ready: bool, now: Instant) -> bool {
        let Some((_, since)) = &self.next else { return false };
        if !ready && now.duration_since(*since) < WARM_MAX {
            return false;
        }
        let (t, _) = self.next.take().unwrap();
        self.current = t;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_keeps_its_source_until_the_new_one_has_a_picture() {
        let t0 = Instant::now();
        let mut h = Handover::new("cam1");
        h.want(&"cam1", t0);
        assert_eq!(h.pending(), None);
        assert!(!h.settle(true, t0), "nothing to switch to");
        h.want(&"cam2", t0);
        assert_eq!(h.pending(), Some(&"cam2"));
        assert!(!h.settle(false, t0 + Duration::from_secs(2)), "no picture yet: cam1 stays");
        assert_eq!(*h.current(), "cam1");
        // Toujours la même voulue : l'attente ne repart pas de zéro.
        h.want(&"cam2", t0 + Duration::from_secs(5));
        assert!(h.settle(true, t0 + Duration::from_secs(6)));
        assert_eq!((*h.current(), h.pending()), ("cam2", None));
    }

    #[test]
    fn a_source_that_never_comes_does_not_keep_the_old_one_on_air() {
        let t0 = Instant::now();
        let mut h = Handover::new("cam1");
        h.want(&"gone", t0);
        assert!(!h.settle(false, t0 + WARM_MAX - Duration::from_millis(1)));
        assert!(h.settle(false, t0 + WARM_MAX));
        assert_eq!(*h.current(), "gone");
    }

    #[test]
    fn changing_its_mind_restarts_the_wait_and_going_back_cancels_it() {
        let t0 = Instant::now();
        let mut h = Handover::new("cam1");
        h.want(&"cam2", t0);
        h.want(&"cam3", t0 + Duration::from_secs(20));
        assert!(!h.settle(false, t0 + WARM_MAX), "cam3 is waited for from when it was asked");
        h.want(&"cam1", t0 + Duration::from_secs(21));
        assert_eq!(h.pending(), None);
        assert!(!h.settle(true, t0 + Duration::from_secs(22)));
    }

    #[test]
    fn a_target_is_not_part_of_the_identity_of_an_output() {
        let (a, b) = (Target::new("x".to_string()), Target::new("y".to_string()));
        assert!(a == b);
        assert!(a.set("z".into()));
        assert!(!a.set("z".into()));
        assert_eq!(a.clone().get(), "z");
    }
}
