# Sürüm Politikası

## Anlamsal sürümleme (SemVer)

`MAJOR.MINOR.PATCH` biçimi kullanılır:

- **MAJOR:** Geriye dönük uyumsuz API değişikliği.
- **MINOR:** Geriye dönük uyumlu yeni özellik.
- **PATCH:** Geriye dönük uyumlu hata/güvenlik düzeltmesi.

`0.x` döneminde MINOR sürümler kırıcı olabilir; bu durum sürüm notlarında
açıkça belirtilir.

## Sürüm etiketleri

- `vX.Y.Z` — kararlı sürüm.
- `vX.Y.Z-rc.N` — sürüm adayı.
- `vX.Y.Z-beta.N` — beta.

## Destek penceresi

- Son MINOR sürüm: tam destek (hata + güvenlik).
- Bir önceki MINOR: yalnızca kritik güvenlik düzeltmeleri (6 ay).
- Daha eski sürümler: desteklenmez.

## Yayın sıklığı

- Güvenlik düzeltmeleri: en geç 30 gün içinde yama sürümü.
- Özellik sürümleri: ihtiyaç bazlı, en az çeyrekte bir.
- Sürüm notları `CHANGELOG.md` dosyasında tutulur (yayın öncesi eklenir).

## API kararlılığı

- Genel (`pub`) API'ler dokümante edilir ve test edilir.
- Deneysel API'ler `#[doc(hidden)]` veya `experimental` özelliği arkasında
  işaretlenir; SemVer garantisi dışındadır.
- Kullanımdan kaldırma (deprecation): en az bir MINOR sürüm boyunca uyarı,
  ardından MAJOR sürümde kaldırma.

## Destek kanalları

- Hata bildirimi: depo issue takibi.
- Güvenlik: `docs/SECURITY.md` süreci.
- Ticari destek/SLA: `docs/legal/SLA.md`.
