//! Undo/redo with coarse-grained coalescing.
//!
//! The history stores document snapshots. Assets are held behind `Arc`, so a
//! snapshot is cheap (scene graph + metadata only). A coalescing key (object +
//! property) merges consecutive edits of the same control, e.g. a slider drag
//! or a mouse resize, into a single undo step.

use std::time::{Duration, Instant};

use crate::document::Document;
use crate::types::ObjectId;

pub const HISTORY_CAPACITY: usize = 200;
pub const COALESCE_WINDOW: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoalesceKey {
    pub object: Option<ObjectId>,
    pub property: String,
}

impl CoalesceKey {
    pub fn new(object: Option<ObjectId>, property: impl Into<String>) -> Self {
        Self {
            object,
            property: property.into(),
        }
    }

    pub fn document(property: impl Into<String>) -> Self {
        Self::new(None, property)
    }
}

pub struct EditorHistory {
    undo: Vec<Document>,
    redo: Vec<Document>,
    /// Last known document state (after the latest recorded mutation).
    last: Document,
    last_key: Option<(CoalesceKey, Instant)>,
    capacity: usize,
}

impl EditorHistory {
    pub fn new(initial: Document) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            last: initial,
            last_key: None,
            capacity: HISTORY_CAPACITY,
        }
    }

    pub fn with_capacity(initial: Document, capacity: usize) -> Self {
        let mut s = Self::new(initial);
        s.capacity = capacity.max(1);
        s
    }

    pub fn reset(&mut self, document: Document) {
        self.undo.clear();
        self.redo.clear();
        self.last = document;
        self.last_key = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Records the state *after* a mutation.
    ///
    /// The first edit of a coalescing run pushes the previous state; following
    /// edits with the same key inside [`COALESCE_WINDOW`] only update the
    /// current snapshot.
    pub fn record(&mut self, current: &Document, key: Option<CoalesceKey>) {
        self.record_at(current, key, Instant::now());
    }

    /// Deterministic variant used by tests.
    pub fn record_at(&mut self, current: &Document, key: Option<CoalesceKey>, now: Instant) {
        let coalesce = match (&key, &self.last_key) {
            (Some(k), Some((prev_key, prev_time))) => {
                k == prev_key && now.duration_since(*prev_time) <= COALESCE_WINDOW
            }
            _ => false,
        };
        self.last_key = key.map(|k| (k, now));
        if coalesce {
            self.last = current.clone();
            return;
        }
        self.undo.push(self.last.clone());
        if self.undo.len() > self.capacity {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last = current.clone();
    }

    /// Id counters must stay monotonic across undo/redo. Restoring a snapshot
    /// verbatim would roll `next_asset_id` back, so the next `add_asset`
    /// reuses an id that caches elsewhere (the renderer decodes assets by id)
    /// still associate with the undone asset's bytes — pasting a new image
    /// after undo would then render the undone image's pixels at the new
    /// image's size. The floor keeps every id ever handed out unique for the
    /// lifetime of the document; gaps in saved ids are harmless.
    fn apply_counter_floor(restored: &mut Document, floor: &Document) {
        restored.next_asset_id = restored.next_asset_id.max(floor.next_asset_id);
        restored.next_object_id = restored.next_object_id.max(floor.next_object_id);
        restored.next_guide_id = restored.next_guide_id.max(floor.next_guide_id);
    }

    pub fn undo(&mut self, current: &mut Document) -> bool {
        let Some(mut previous) = self.undo.pop() else {
            return false;
        };
        Self::apply_counter_floor(&mut previous, current);
        let now = std::mem::replace(current, previous);
        self.redo.push(now);
        self.last = current.clone();
        self.last_key = None;
        true
    }

    pub fn redo(&mut self, current: &mut Document) -> bool {
        let Some(mut next) = self.redo.pop() else {
            return false;
        };
        Self::apply_counter_floor(&mut next, current);
        let now = std::mem::replace(current, next);
        self.undo.push(now);
        self.last = current.clone();
        self.last_key = None;
        true
    }

    /// Ends a coalescing run (e.g. on mouse release).
    pub fn break_coalescing(&mut self) {
        self.last_key = None;
    }
}

impl Clone for EditorHistory {
    fn clone(&self) -> Self {
        Self {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            last: self.last.clone(),
            last_key: self.last_key.clone(),
            capacity: self.capacity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ObjectKind, SceneObject, TextObject, Transform};

    fn doc_with_text(x: f32) -> Document {
        let mut doc = Document::new();
        let text = TextObject {
            content: "hi".into(),
            ..Default::default()
        };
        doc.add_object(SceneObject::new(
            0,
            "t",
            Transform::new(x, 0.0, 50.0, 20.0),
            ObjectKind::Text(text),
        ));
        doc
    }

    fn x(doc: &Document) -> f32 {
        doc.objects[0].transform.x
    }

    #[test]
    fn coalesces_same_key_within_window() {
        let initial = doc_with_text(0.0);
        let mut history = EditorHistory::new(initial.clone());
        let t0 = Instant::now();
        let mut doc = initial;
        for i in 1..=5 {
            doc.objects[0].transform.x = i as f32 * 10.0;
            history.record_at(
                &doc,
                Some(CoalesceKey::new(Some(1), "drag")),
                t0 + Duration::from_millis(50 * i),
            );
        }
        assert!(history.can_undo());
        assert!(history.undo(&mut doc));
        assert_eq!(x(&doc), 0.0, "one undo reverses the whole drag");
    }

    #[test]
    fn new_key_breaks_coalescing() {
        let initial = doc_with_text(0.0);
        let mut history = EditorHistory::new(initial.clone());
        let t0 = Instant::now();
        let mut doc = initial;
        doc.objects[0].transform.x = 10.0;
        history.record_at(&doc, Some(CoalesceKey::new(Some(1), "drag")), t0);
        doc.objects[0].transform.x = 20.0;
        history.record_at(
            &doc,
            Some(CoalesceKey::new(Some(1), "rotate")),
            t0 + Duration::from_millis(10),
        );
        history.undo(&mut doc);
        assert_eq!(x(&doc), 10.0);
        history.undo(&mut doc);
        assert_eq!(x(&doc), 0.0);
    }

    #[test]
    fn redo_and_new_mutation_clears_redo() {
        let initial = doc_with_text(0.0);
        let mut history = EditorHistory::new(initial.clone());
        let mut doc = initial;
        doc.objects[0].transform.x = 10.0;
        history.record(&doc, None);
        assert!(history.undo(&mut doc));
        assert!(history.can_redo());
        assert!(history.redo(&mut doc));
        assert_eq!(x(&doc), 10.0);
        assert!(history.undo(&mut doc));
        doc.objects[0].transform.x = 99.0;
        history.record(&doc, None);
        assert!(!history.can_redo());
    }

    #[test]
    fn undo_and_redo_never_reuse_asset_or_object_ids() {
        let initial = Document::new();
        let mut history = EditorHistory::new(initial.clone());
        let mut doc = initial;
        let first = doc.add_asset("a.png", "a.png", 2, 2, vec![1, 2, 3]);

        doc.add_object(SceneObject::new(
            0,
            "img",
            Transform::new(0.0, 0.0, 2.0, 2.0),
            ObjectKind::Text(TextObject::default()),
        ));
        history.record(&doc, None);

        // Undo rolls the document back; a following add must NOT recycle the
        // undone ids (asset ids key the renderer's decoded-image cache).
        assert!(history.undo(&mut doc));
        let after_undo = doc.add_asset("b.png", "b.png", 4, 4, vec![9, 9, 9, 9]);
        assert_ne!(after_undo, first, "asset id must not be reused after undo");
        assert_eq!(
            doc.asset(after_undo).unwrap().data.as_slice(),
            &[9, 9, 9, 9]
        );

        // Same guarantee on the redo path: undo again, redo, then add.
        history.record(&doc, None);
        let undone = doc.add_asset("c.png", "c.png", 1, 1, vec![7]);
        assert!(history.undo(&mut doc));
        assert!(history.redo(&mut doc));
        let after_redo = doc.add_asset("d.png", "d.png", 1, 1, vec![8]);
        assert_ne!(after_redo, undone, "asset id must not be reused after redo");
        assert_eq!(doc.asset(after_redo).unwrap().data.as_slice(), &[8]);

        // Object ids share the same monotonic guarantee.
        let obj_after = doc.add_object(SceneObject::new(
            0,
            "o",
            Transform::new(0.0, 0.0, 1.0, 1.0),
            ObjectKind::Text(TextObject::default()),
        ));
        assert!(history.undo(&mut doc));
        let obj2 = doc.add_object(SceneObject::new(
            0,
            "o2",
            Transform::new(0.0, 0.0, 1.0, 1.0),
            ObjectKind::Text(TextObject::default()),
        ));
        assert_ne!(obj2, obj_after, "object id must not be reused after undo");
    }

    #[test]
    fn capacity_is_bounded() {
        let initial = doc_with_text(0.0);
        let mut history = EditorHistory::with_capacity(initial.clone(), 3);
        let mut doc = initial;
        for i in 1..=10 {
            doc.objects[0].transform.x = i as f32;
            history.record(&doc, None);
        }
        assert_eq!(history.undo_len(), 3);
    }
}
