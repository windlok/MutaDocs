//! Tile cache modülü.
//!
//! Büyük sayfaların zoomlu görünümünde performans için sayfaları kare
//! parçalara (tile) böler ve daha önce render edilen görüntüleme listelerini
//! (DisplayList) önbelleğe alır.
//!
//! Önbellek anahtarı: (sayfa_no, tile_x, tile_y, zoom_seviyesi).

pub mod tile_cache;

pub use tile_cache::{TileCache, TileKey, TILE_SIZE};
