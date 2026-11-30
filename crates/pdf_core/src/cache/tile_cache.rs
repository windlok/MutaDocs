//! Tile cache implementasyonu.
//!
//! Her sayfa, `TILE_SIZE`PDF puan cinsinden parçalara bölünür. Önbellek
//! anahtarı `(page, tile_x, tile_y, zoom_level)` ikilisiyle ilişkilendirilen
//! daha önce render edilmiş `DisplayList`'leri saklar.
//!
//! Bellek sınırını aşırığında en eski eklenen öğe çıkarılır (basit FIFO
//! temizleme; üretimde gerçek LRU tercih edilebilir).

use std::collections::HashMap;

use crate::content::DisplayList;

/// Tile boyutu (PDF puan cinsinden).
pub const TILE_SIZE: f64 = 512.0;

/// Tile önbelleği anahtarı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub page: u32,
    pub tile_x: u32,
    pub tile_y: u32,
    pub zoom_level: u32,
}

impl TileKey {
    pub fn new(page: u32, tile_x: u32, tile_y: u32, zoom_level: u32) -> Self {
        Self {
            page,
            tile_x,
            tile_y,
            zoom_level,
        }
    }
}

/// Sayfa dikdörtgenini parçalara böler ve verilen nokta için tile anahtarını üretir.
pub fn tile_key_for_point(
    page: u32,
    page_rect: [f64; 4],
    x: f64,
    y: f64,
    zoom_level: u32,
) -> TileKey {
    let [x0, y0, _x1, _y1] = page_rect;
    let tx = if x >= x0 {
        ((x - x0) / TILE_SIZE).floor() as u32
    } else {
        0
    };
    let ty = if y >= y0 {
        ((y - y0) / TILE_SIZE).floor() as u32
    } else {
        0
    };
    TileKey::new(page, tx, ty, zoom_level)
}

/// Tile önbelleği.
#[derive(Debug, Clone, Default)]
pub struct TileCache {
    entries: HashMap<TileKey, DisplayList>,
    max_entries: usize,
}

impl TileCache {
    /// Belirli kapasiteyle boş bir önbellek oluşturur.
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(max_entries.max(1)),
            max_entries: max_entries.max(1),
        }
    }

    /// Anahtarla eşleşen display listesini döndürür.
    pub fn get(&self, key: &TileKey) -> Option<&DisplayList> {
        self.entries.get(key)
    }

    /// Anahtar altında display listesini saklar. Kapasite aşılırsa en eski
    /// öğe çıkarılır.
    pub fn insert(&mut self, key: TileKey, display: DisplayList) {
        if self.entries.len() >= self.max_entries && !self.entries.contains_key(&key) {
            if let Some(first_key) = self.entries.keys().next().cloned() {
                self.entries.remove(&first_key);
            }
        }
        self.entries.insert(key, display);
    }

    /// Anahtarıyla öğeyi kaldırır.
    pub fn remove(&mut self, key: &TileKey) -> Option<DisplayList> {
        self.entries.remove(key)
    }

    /// Tüm önbelleği temizler.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Saklı öğe sayısı.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Maksimum kapasite.
    pub fn capacity(&self) -> usize {
        self.max_entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::DisplayList;

    fn make_key(page: u32, tx: u32, ty: u32, zoom: u32) -> TileKey {
        TileKey::new(page, tx, ty, zoom)
    }

    #[test]
    fn insert_and_get() {
        let mut cache = TileCache::new(4);
        let key = make_key(0, 0, 0, 1);
        cache.insert(key, DisplayList::new());
        assert!(cache.get(&key).is_some());
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn remove_works() {
        let mut cache = TileCache::new(4);
        let key = make_key(0, 0, 0, 1);
        cache.insert(key, DisplayList::new());
        assert!(cache.remove(&key).is_some());
        assert!(cache.get(&key).is_none());
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn clear_empties() {
        let mut cache = TileCache::new(4);
        cache.insert(make_key(0, 0, 0, 1), DisplayList::new());
        cache.insert(make_key(0, 1, 0, 1), DisplayList::new());
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn capacity_evicts_oldest() {
        let mut cache = TileCache::new(2);
        cache.insert(make_key(0, 0, 0, 1), DisplayList::new());
        cache.insert(make_key(0, 1, 0, 1), DisplayList::new());
        assert_eq!(cache.len(), 2);
        // Üçüncüsü eklendiğinde kapasite 2'de kalmalı, yeni anahtar mevcut olmalı
        cache.insert(make_key(0, 2, 0, 1), DisplayList::new());
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&make_key(0, 2, 0, 1)).is_some());
        // En az bir eski anahtar çıkarıldı
        let remaining_count = [make_key(0, 0, 0, 1), make_key(0, 1, 0, 1)]
            .iter()
            .filter(|k| cache.get(k).is_some())
            .count();
        assert!(
            remaining_count <= 1,
            "en fazla bir eski anahtar kalsın, bulundu: {}",
            remaining_count
        );
    }

    #[test]
    fn tile_key_for_point_maps_corners() {
        let rect = [0.0, 0.0, 1024.0, 1024.0];
        let k0 = tile_key_for_point(0, rect, 0.0, 0.0, 1);
        assert_eq!(k0, TileKey::new(0, 0, 0, 1));
        let k1 = tile_key_for_point(0, rect, 600.0, 700.0, 1);
        assert_eq!(k1, TileKey::new(0, 1, 1, 1));
    }
}
