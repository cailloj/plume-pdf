//! Historique Annuler / Rétablir des éléments ajoutés.

use std::time::{Duration, Instant};

/// Nombre d'étapes conservées.
const LIMIT: usize = 100;
/// Les changements d'un même élément plus rapprochés que cela forment une seule étape.
const MERGE_WINDOW: Duration = Duration::from_secs(1);

pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// Dernière modification, pour regrouper les frappes d'une même saisie.
    last_edit: Option<(u64, Instant)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }
}

impl<T> History<T> {
    /// À appeler avec l'état précédent une fois la modification faite.
    /// `merge` désigne l'élément modifié quand la modification peut se fondre
    /// dans la précédente (saisie, petits déplacements au clavier).
    pub fn record(&mut self, before: T, merge: Option<u64>, now: Instant) {
        let same_edit = merge.is_some_and(|id| {
            self.last_edit
                .is_some_and(|(last, at)| last == id && now.duration_since(at) < MERGE_WINDOW)
        });
        if !same_edit {
            self.undo.push(before);
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
        }
        self.last_edit = merge.map(|id| (id, now));
        self.redo.clear();
    }

    /// Remplace `current` par l'état précédent (ou suivant). Renvoie `true` si
    /// quelque chose a changé.
    pub fn step(&mut self, current: &mut T, backwards: bool) -> bool {
        let (from, to) = if backwards {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(state) = from.pop() else {
            return false;
        };
        to.push(std::mem::replace(current, state));
        self.last_edit = None;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annuler_puis_retablir() {
        let mut history = History::default();
        let now = Instant::now();
        let mut state = 1;
        history.record(state, None, now);
        state = 2;
        assert!(history.step(&mut state, true));
        assert_eq!(state, 1);
        assert!(history.step(&mut state, false));
        assert_eq!(state, 2);
        assert!(!history.step(&mut state, false), "rien à rétablir");
    }

    #[test]
    fn une_saisie_rapide_forme_une_seule_etape() {
        let mut history = History::default();
        let start = Instant::now();
        let mut state = "";
        for (text, delay) in [("a", 0), ("ab", 300), ("abc", 600)] {
            history.record(state, Some(7), start + Duration::from_millis(delay));
            state = text;
        }
        // Une pause, puis une nouvelle saisie : nouvelle étape.
        history.record(state, Some(7), start + Duration::from_millis(2000));
        state = "abcd";
        assert!(history.step(&mut state, true));
        assert_eq!(state, "abc");
        assert!(history.step(&mut state, true));
        assert_eq!(state, "");
        assert!(!history.can_undo());
    }

    #[test]
    fn une_nouvelle_modification_efface_le_retablissement() {
        let mut history = History::default();
        let now = Instant::now();
        let mut state = 0;
        history.record(state, None, now);
        state = 1;
        history.step(&mut state, true);
        assert!(history.can_redo());
        history.record(state, None, now);
        assert!(!history.can_redo());
    }

    #[test]
    fn l_historique_est_borne() {
        let mut history = History::default();
        let now = Instant::now();
        for i in 0..LIMIT + 20 {
            history.record(i, None, now);
        }
        let mut state = usize::MAX;
        let mut steps = 0;
        while history.step(&mut state, true) {
            steps += 1;
        }
        assert_eq!(steps, LIMIT);
        assert_eq!(state, 20, "les plus anciennes étapes sont oubliées");
    }
}
