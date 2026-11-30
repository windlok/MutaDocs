# Hizmet Düzeyi Sözleşmesi (SLA) — Taslak

> **UYARI:** Bu bir hukuki/operasyonel taslaktır. Yayına almadan önce
> hukuk ve operasyon ekiplerinizle doğrulayın. `MutaLabs`, `tastay2@gmail.com`
> alanlarını doldurun.

Son güncelleme: `2026-11-28`

## 1. Kapsam

Bu SLA, ticari lisans kapsamında sağlanan destek hizmetlerini tanımlar.
Açık kaynak kullanımı bu SLA kapsamı dışındadır (topluluk desteği).

## 2. Destek kanalları

- E-posta: `tastay2@gmail.com`
- Destek portalı: `https://mutadocs.example/support`
- Çalışma saatleri: Hafta içi 09:00–18:00 `TR (UTC+3)`

## 3. Öncelik seviyeleri ve yanıt süreleri

| Öncelik | Tanım | İlk yanıt | Durum güncellemesi |
|---|---|---|---|
| P0 — Kritik | Üretimde tam kesinti / veri kaybı / güvenlik açığı | 4 saat | Her 4 saat |
| P1 — Yüksek | Ana işlev bozuk, geçici çözüm yok | 1 iş günü | Günlük |
| P2 — Orta | Kısmi işlev kaybı, geçici çözüm var | 3 iş günü | 3 günde bir |
| P3 — Düşük | Kozmetik/soru/özellik talebi | 5 iş günü | Haftalık |

Yanıt süresi, destek talebinin kayda geçtiği andan itibaren işler.
Çözüm süresi garanti edilmez; hedef, makul ticari çabayla en kısa sürede
düzeltmedir.

## 4. Bakım pencereleri

- Planlı bakım: önceden `[X]` gün bildirimle, ayda en fazla `[Y]` saat.
- Acil güvenlik yamaları: bildirim olmaksızın uygulanabilir.

## 5. Kapsam dışı

- Üçüncü taraf altyapı (işletim sistemi, GPU, tarayıcı) kaynaklı sorunlar.
- Kullanıcı tarafından değiştirilmiş kaynak koddan kaynaklanan hatalar.
- PDF dosya içeriğinin hukuki/veri sorumluluğu.

## 6. Hizmet kredisi (varsa)

Aylık çalışma süresi hedefi `[%99,9]`'dur. Hedefin altında kalınması
halinde, aylık lisans bedelinin `[%X]`'i oranında hizmet kredisi
uygulanabilir. Krediler tek başvuru yoludur.

## 7. Raporlama

Aylık destek özeti: açılan/kapanan talepler, ortalama yanıt süresi,
P0/P1 sayısı ve kök neden özeti.

## 8. Sorumluluk

Bu SLA'da belirtilen yanıt süreleri hedef niteliğindedir; aksi yazılı
olarak kararlaştırılmadıkça tazminat doğurmaz.
