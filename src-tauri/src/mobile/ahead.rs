//! Tracks the engine works through by itself while the page is asleep.
//!
//! The page keeps upstream's queue: it starts a track, waits for the answer and starts the next one. iPadOS puts
//! the page to sleep within seconds of the person leaving the app, so the page also tells the engine what is
//! still waiting. The engine carries on from that list, and when the page asks for a track that is already done,
//! it gets the answer at once.
use std::collections::{HashMap, HashSet, VecDeque};

pub struct Ahead<Item, Answer> {
    asleep: bool,
    waiting: VecDeque<(String, Item)>,
    /// Everything started. `None` until it is done.
    taken: HashMap<String, Option<Answer>>,
    /// Of the list the page sent last: how many are done, and how many there were.
    finished: usize,
    total: usize,
}

/// What to do with a track the page asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Claim<Answer> {
    /// Nobody has it: analyse it now, then call `answered`.
    Yours,
    /// Somebody is on it: ask again shortly.
    Busy,
    Done(Answer),
}

impl<Item, Answer> Ahead<Item, Answer> {
    pub fn new() -> Self {
        Self { asleep: false, waiting: VecDeque::new(), taken: HashMap::new(), finished: 0, total: 0 }
    }

    /// The page's whole list of tracks that have not started. An empty list also cancels.
    /// Answers to tracks that are not on it go: this page will not ask for them, for example after a reload.
    pub fn page_waits_for(&mut self, items: impl IntoIterator<Item = (String, Item)>) {
        let (started, waiting): (VecDeque<_>, VecDeque<_>) = items.into_iter().partition(|(id, _)| self.taken.contains_key(id));
        let wanted: HashSet<String> = started.into_iter().map(|(id, _)| id).collect();
        self.taken.retain(|id, answer| answer.is_none() || wanted.contains(id));
        self.waiting = waiting;
        self.finished = 0;
        self.total = self.waiting.len();
    }

    pub fn page_sleeps(&mut self, asleep: bool) { self.asleep = asleep; }

    /// The next track for the engine, if the page is asleep and fewer than `limit` are under way.
    pub fn take(&mut self, limit: usize) -> Option<(String, Item)> {
        if !self.asleep || self.busy() >= limit { return None; }
        let next = self.waiting.pop_front()?;
        self.taken.insert(next.0.clone(), None);
        Some(next)
    }

    pub fn done(&mut self, id: &str, answer: Answer) {
        self.finished = self.total.min(self.finished + 1);
        self.taken.insert(id.to_owned(), Some(answer));
    }

    /// The page asks for a track. Whoever gets `Yours` analyses it, so no track is analysed twice.
    pub fn claim(&mut self, id: &str) -> Claim<Answer> {
        match self.taken.get(id) {
            Some(None) => return Claim::Busy,
            Some(Some(_)) => if let Some(Some(answer)) = self.taken.remove(id) { return Claim::Done(answer) },
            None => {},
        }
        self.waiting.retain(|(waiting, _)| waiting != id);
        self.taken.insert(id.to_owned(), None);
        Claim::Yours
    }

    /// The page has the answer to a track it analysed itself.
    pub fn answered(&mut self, id: &str) {
        self.taken.remove(id);
        self.finished = self.total.min(self.finished + 1);
    }

    fn busy(&self) -> usize { self.taken.values().filter(|answer| answer.is_none()).count() }
    pub fn counts(&self) -> (usize, usize) { (self.finished, self.total) }
    /// Nothing is waiting and nothing is under way.
    pub fn idle(&self) -> bool { self.waiting.is_empty() && self.busy() == 0 }
}

#[cfg(test)]
mod tests {
    use super::{Ahead, Claim};

    fn list(ids: &[&str]) -> Vec<(String, u8)> { ids.iter().map(|id| ((*id).to_owned(), 0)).collect() }

    #[test]
    fn the_engine_waits_while_the_page_is_awake() {
        let mut queue: Ahead<u8, &str> = Ahead::new();
        queue.page_waits_for(list(&["a", "b"]));
        assert_eq!(queue.take(1), None);
        assert_eq!(queue.claim("a"), Claim::Yours);
    }

    #[test]
    fn a_sleeping_page_finds_its_tracks_done_and_none_is_done_twice() {
        let mut queue = Ahead::new();
        queue.page_waits_for(list(&["a", "b", "c", "d"]));
        // The page started `a` itself, then fell asleep.
        assert_eq!(queue.claim("a"), Claim::Yours);
        queue.page_sleeps(true);
        assert_eq!(queue.take(1), None, "the page's own track counts");
        queue.answered("a");
        let mut by_engine = Vec::new();
        while let Some((id, _)) = queue.take(1) {
            assert_eq!(queue.take(1), None, "one at a time");
            by_engine.push(id.clone());
            queue.done(&id, "kept");
            if by_engine.len() == 2 { break; }
        }
        let (third, _) = queue.take(1).unwrap();
        // The person comes back while `d` is under way.
        queue.page_sleeps(false);
        assert_eq!(by_engine, ["b", "c"]);
        assert_eq!(third, "d");
        // The page may send its old list again before it asks for `b`.
        queue.page_waits_for(list(&["b", "c", "d"]));
        assert_eq!(queue.claim("b"), Claim::Done("kept"));
        assert_eq!(queue.claim("c"), Claim::Done("kept"));
        assert_eq!(queue.claim("d"), Claim::Busy);
        queue.done("d", "kept");
        assert_eq!(queue.claim("d"), Claim::Done("kept"));
        assert!(queue.idle());
    }

    #[test]
    fn cancelling_in_the_page_empties_the_engines_list() {
        let mut queue: Ahead<u8, &str> = Ahead::new();
        queue.page_waits_for(list(&["a", "b"]));
        queue.page_waits_for(list(&[]));
        queue.page_sleeps(true);
        assert_eq!(queue.take(1), None);
        assert!(queue.idle());
    }

    #[test]
    fn a_new_page_never_gets_an_old_answer() {
        let mut queue = Ahead::new();
        queue.page_waits_for(list(&["a", "b"]));
        queue.page_sleeps(true);
        let (id, _) = queue.take(1).unwrap();
        queue.done(&id, "old settings");
        // iPadOS threw the sleeping page away. The new one starts with an empty list.
        queue.page_sleeps(false);
        queue.page_waits_for(list(&[]));
        assert!(queue.idle());
        assert_eq!(queue.claim("a"), Claim::Yours);
    }

    #[test]
    fn a_track_can_be_analysed_again_later() {
        let mut queue = Ahead::new();
        queue.page_waits_for(list(&["a"]));
        queue.page_sleeps(true);
        let (id, _) = queue.take(1).unwrap();
        queue.done(&id, "first");
        queue.page_sleeps(false);
        assert_eq!(queue.claim("a"), Claim::Done("first"));
        assert_eq!(queue.claim("a"), Claim::Yours);
    }
}
