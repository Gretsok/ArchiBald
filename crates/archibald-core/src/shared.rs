//! Rangements de [`Project`](crate::Project) dont les copies partagent tout ce qu'elles ont en
//! commun. L'application en tient plusieurs à la fois (affichée, analysée, départ d'une
//! transaction, avant et après une relecture) : recopiées en entier, un très gros projet prenait
//! des gigaoctets et du temps à chaque changement.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

/// Modifier une copie ne recopie que la liste des pointeurs, et l'élément touché.
#[derive(Debug)]
pub(crate) struct Table<K, V>(Arc<BTreeMap<K, Arc<V>>>);

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self(Arc::new(BTreeMap::new()))
    }
}

impl<K, V> Clone for Table<K, V> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// Ce qui est partagé est égal, sans le comparer.
impl<K: Eq, V: PartialEq> PartialEq for Table<K, V> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || self.0.len() == other.0.len()
                && (self.0.iter().zip(other.0.iter()))
                    .all(|((k, v), (l, w))| k == l && (Arc::ptr_eq(v, w) || v == w))
    }
}

impl<K: Copy + Ord, V: Clone> Table<K, V> {
    pub fn get(&self, key: &K) -> Option<&V> {
        self.0.get(key).map(|v| &**v)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.0.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.values().map(|v| &**v)
    }

    pub fn insert(&mut self, key: K, value: V) {
        Arc::make_mut(&mut self.0).insert(key, Arc::new(value));
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        // Absent, il n'y a rien à détacher des autres copies.
        if !self.0.contains_key(key) {
            return None;
        }
        let removed = Arc::make_mut(&mut self.0).remove(key)?;
        Some(Arc::unwrap_or_clone(removed))
    }
}

/// Les valeurs sortent triées, donc dans un ordre stable.
#[derive(Debug)]
pub(crate) struct OneToMany<K, V>(Arc<HashMap<K, Arc<BTreeSet<V>>>>);

impl<K, V> Default for OneToMany<K, V> {
    fn default() -> Self {
        Self(Arc::new(HashMap::new()))
    }
}

impl<K, V> Clone for OneToMany<K, V> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<K: Copy + Eq + Hash, V: Copy + Ord> OneToMany<K, V> {
    pub fn of(&self, key: K) -> impl Iterator<Item = V> {
        let values = self.0.get(&key);
        values.into_iter().flat_map(|v| v.iter().copied())
    }

    pub fn set_present(&mut self, key: K, value: V, present: bool) {
        if present {
            let values = Arc::make_mut(&mut self.0).entry(key).or_default();
            Arc::make_mut(values).insert(value);
            return;
        }
        if !self.0.contains_key(&key) {
            return;
        }
        let lists = Arc::make_mut(&mut self.0);
        if let Some(values) = lists.get_mut(&key) {
            let values = Arc::make_mut(values);
            values.remove(&value);
            if values.is_empty() {
                lists.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_independent_and_equality_follows_the_content() {
        let mut one = Table::default();
        (0..5).for_each(|i| one.insert(i, i.to_string()));
        let mut two = one.clone();
        assert!(one == two);
        assert_eq!(two.remove(&9), None);
        assert!(Arc::ptr_eq(&one.0, &two.0), "rien n'a changé");
        assert_eq!(two.remove(&3).as_deref(), Some("3"));
        assert!(one != two && one.get(&3).is_some() && two.get(&3).is_none());
        two.insert(3, "3".into());
        assert!(one == two, "même contenu, rangé à part");
        two.insert(3, "trois".into());
        assert!(one != two);

        let mut links = OneToMany::default();
        links.set_present(1, "b", true);
        links.set_present(1, "a", true);
        let copy = links.clone();
        links.set_present(1, "a", false);
        links.set_present(2, "a", false);
        assert_eq!(links.of(1).collect::<Vec<_>>(), ["b"]);
        assert_eq!(copy.of(1).collect::<Vec<_>>(), ["a", "b"]);
        links.set_present(1, "b", false);
        assert!(links.0.is_empty());
    }
}
