# Gizlilik ve Veri İşleme — Taslak

> **UYARI:** Yayın öncesi hukuk/veri koruma uzmanına doğrulatın.
> `MutaLabs`, `tastay2@gmail.com` alanlarını doldurun.

Son güncelleme: `2026-11-28`

## 1. Özet

MutaDocs masaüstü uygulaması ve `pdf_core` motoru **yerel (offline)**
çalışacak şekilde tasarlanmıştır. Varsayılan olarak:

- Belge içeriği hiçbir sunucuya gönderilmez.
- Telemetri/analitik toplanmaz.
- Kullanıcı hesabı oluşturulmaz.
- Ağ erişimi yalnızca kullanıcı açıkça bir özelliği (örn. zaman damgası,
  OCSP/CRL doğrulama) tetiklerse yapılır.

## 2. İşlenen veriler

| Veri | Amaç | Saklama |
|---|---|---|
| Açılan PDF dosyası | Görüntüleme/render | Yalnızca bellek; kapatınca silinir |
| Son açılan dosya yolu (isteğe bağlı) | Kullanıcı deneyimi | Yerel ayar dosyası |
| Çökme günlüğü (isteğe bağlı, varsayılan kapalı) | Hata ayıklama | Yerel, `[X]` gün |

## 3. Ağ erişimi

Aşağıdaki özellikler kullanıldığında ilgili üçüncü taraf servislere
bağlantı kurulabilir; bu işlemler kullanıcı tarafından başlatılır:

- Zaman damgası (TSA) — `https://freetsa.org`
- OCSP/CRL — sertifika sağlayıcısının adresi
- Lisans etkinleştirme (varsa) — `https://mutadocs.example/license`

Bu isteklerde yalnızca teknik olarak gerekli veri (hash, sertifika seri
numarası) iletilir; belge içeriği gönderilmez.

## 4. Alt işleyiciler

| Sağlayıcı | Hizmet | Konum |
|---|---|---|
| `MutaLabs` | Lisans doğrulama | `Türkiye` |

## 5. Kullanıcı hakları

KVKK/GDPR kapsamında erişim, düzeltme, silme ve itiraz haklarınız için
`tastay2@gmail.com` adresine başvurabilirsiniz. Yerel veriler uygulama ayarlarından
veya işletim sistemi üzerinden silinebilir.

## 6. Çocukların verileri

Yazılım 16 yaş altı kullanıcılara yönelik değildir ve bilerek veri
toplamaz.

## 7. Değişiklikler

Bu politika güncellendiğinde sürüm notlarında duyurulur.
