# webOS Lab

LG webOS TV uygulamalarını bilgisayarda test etmek için masaüstü uygulaması. Bir `.ipk` açarsın, webOS sürümünü ve TV türünü seçersin, uygulama o sürümün kendi tarayıcı motorunda açılır. Logları, Luna çağrılarını ve sürüm uyumluluğunu tek ekranda görürsün. Windows, macOS ve Linux'ta çalışır.

*English: a desktop lab for LG webOS TV apps. Open an .ipk, pick a webOS version (3 to 26) and a TV profile (retail, Developer Mode, rooted), and the app runs in the Chromium build that version ships, with simulated Luna services, the app's own JS services, a permission matrix, a compatibility scan and a log viewer.*

![webOS Lab ana ekranı](docs/screenshots/main.png)

## Hızlı başlangıç

1. [Releases](../../releases) sayfasından işletim sistemine uygun paketi indir ve kur.
2. **Open .ipk** ile paketini aç ya da dosyayı pencereye sürükle. Uygulama klasörü de açılabilir.
3. Üstten webOS sürümünü ve TV türünü seç: **Retail**, **Developer Mode** ya da **Rooted**.
4. Motor indirilmemişse **Download engine** de. Motorlar sürüm başına bir kez indirilir.
5. **Launch** de. Uygulama 1920×1080 ekranlı bir TV penceresinde açılır. Kumanda tuşlarını ekrandaki düğmelerle ya da klavyeyle gönderebilirsin.

## Ekranlar

### Motorlar

Her webOS sürümü kendi Chromium sürümüyle çalışır. Motorlar Chromium'un herkese açık snapshot deposundan indirilir; istersen bir sürüm için kendi tarayıcını gösterebilirsin.

![Engines sekmesi](docs/screenshots/engines.png)

### Uyumluluk taraması

Paketteki bütün JavaScript dosyalarını ve sayfa içi scriptleri tarar, kullanılan dil özelliklerini ve API'leri her webOS sürümünün motoruyla karşılaştırır. Bir satıra tıklayınca o sürümde sorun çıkaran özellikleri dosya ve satır numarasıyla görürsün. Sözdizimi sonuçları kesindir, API sonuçları isme dayalı ipucudur.

![Compatibility sekmesi](docs/screenshots/compatibility.png)

### Yetkiler

Her Luna servisi için TV türüne göre izin ver, reddet ya da "servis yok" seçilir. Reddedilen çağrı TV'deki gibi `Denied method call` hatası döner. Kurallar yukarıdan aşağıya okunur, ilk eşleşen karar verir.

![Permissions sekmesi](docs/screenshots/permissions.png)

## Özellikler

- **Paket kontrolü:** `appinfo.json` alanları, id biçimi, sürüm, ikonlar, `disableBackHistoryAPI` ve webOS 26 için `requiredACG` kontrol edilir. Servisler ve native ikili dosyalar listelenir.
- **Sahte Luna servisleri:** `PalmServiceBridge`, `webOS.service.request` ve `PalmSystem` uygulamanın içine eklenir. Bağlantı, sistem bilgisi, cihaz kimliği, ses, uygulama yöneticisi, db8, bildirim, ayarlar, saat, güç ve giriş durumu gibi servisler gerçeğe yakın cevap verir. Her cevabı **Mocks** sekmesinden değiştirebilirsin.
- **Uygulamanın kendi servisleri:** Paketteki JavaScript servisleri (`usr/palm/services/...`) bilgisayardaki Node.js ile gerçekten çalışır, uygulamanın bu servislere yaptığı çağrılar gerçek koda gider. Güvenlik için servislerin bilgisayarda program başlatması ve başka süreçlere sinyal göndermesi engellenir ve loglanır. İzin vermek için `WEBOS_LAB_ALLOW_EXEC=1` ayarlanır. Node.js kurulu değilse bu çağrılar "no mock" olarak görünür.
- **TV profilleri:** Retail, Developer Mode ve Rooted. Rooted profilde Homebrew Channel servisi (`org.webosbrew.hbchannel.service`) vardır; `exec` komutları loglanır ama bilgisayarda çalıştırılmaz.
- **ACG kontrolü:** webOS 26 seçiliyken `requiredACG` tanımlıysa, listede olmayan bir izin grubuna ait çağrı reddedilir.
- **TV'deki klasör yolu:** Uygulama TV'deki kurulum yolundan açılır (`/media/developer/apps/usr/palm/applications/<id>/`, retail profilde `/media/cryptofs/...`). Kendi klasörünü `location.pathname` ile bulan uygulamalar TV'dekiyle aynı yolu görür.
- **HDMI girişleri:** `ext://hdmi:1` gibi TV girişleri bilgisayarda yoktur; yerlerinde renk çubuklu test deseni gösterilir.
- **Kumanda:** Ok tuşları, OK, Back (461), renkli tuşlar (403–406) ve `webOSRelaunch` ile yeniden başlatma parametreleri. TV penceresinde Esc ve Backspace Back, F1–F4 renkli tuşlardır.
- **Loglar:** console, hata, ağ (XHR/fetch), Luna, servis, sistem ve motor logları. Seviye, kaynak, sürüm ve TV türüne göre süzülür, JSON ya da metin olarak dışa aktarılır. **Luna calls** sekmesinde her çağrının isteği ve cevapları açılır.
- **DevTools:** Çalışan uygulama için Chromium'un geliştirici araçlarını açar.

## webOS sürümleri ve motorlar

| webOS TV | Model yılı | Motor | Windows | macOS | Linux |
| --- | --- | --- | --- | --- | --- |
| 1.x, 2.x | 2014–2015 | WebKit | tarama | tarama | tarama |
| 3.x | 2016–2017 | Chromium 38 | ✓ | tarama | tarama |
| 4.x | 2018 | Chromium 53 | ✓ | ✓ | tarama |
| 5.x | 2020 | Chromium 68 | ✓ | ✓ | ✓ |
| 6.x | 2021 | Chromium 79 | ✓ | ✓ | ✓ |
| 22 | 2022 | Chromium 87 | ✓ | ✓ | ✓ |
| 23 | 2023 | Chromium 94 | ✓ | ✓ | ✓ |
| 24 | 2024 | Chromium 108 | ✓ | ✓ | ✓ |
| 25 | 2025 | Chromium 120 | ✓ | ✓ | ✓ |
| 26 | 2026 | Chromium 132 | ✓ | ✓ | ✓ |

"tarama": o sürüm o işletim sisteminde çalıştırılamaz, ama uyumluluk taraması yapılır. Windows ve Linux sütunları her sürümde CI'da motor açılarak doğrulanır; macOS sütunu henüz bir Mac'te denenmedi.

- webOS 1.x ve 2.x'in WebKit motorlarının masaüstü sürümü yoktur.
- Chromium 38 macOS'ta çalışmaz. Apple Silicon Mac'te Chromium 92'den eski motorlar Rosetta ile çalışır.
- Güncel Linux dağıtımlarında (Ubuntu 24.04'te denendi) Chromium 38 ve 53 açılmaz: `libgconf-2` kaldırılmıştır, kütüphane bulunsa bile sistemdeki GTK ve HarfBuzz ile çakışıp çökerler.

## Komut satırı

Bir paketi açılışta yükleyip doğrudan çalıştırmak ve logları JSON satırları olarak dosyaya yazmak için:

```sh
webos-lab --version 24 --profile root --launch --log-file logs.jsonl app.ipk
```

- `--version`: `3`, `4`, `5`, `6`, `22` ile `26` arası
- `--profile`: `retail`, `devmode` ya da `root`
- `--params`: başlatma parametreleri (JSON)

Paketin özetini (uygulamalar, appinfo kontrolü, servisler, native ikili dosyaların mimarisi ve kütüphaneleri) JSON olarak yazıp kapanmak için:

```sh
webos-lab --report rapor.json app.ipk
```

## Sınırlar

- Bu bir simülasyondur, TV'nin yerine geçmez. DRM, donanım video çözücüleri, TV performansı ve bellek sınırı taklit edilmez.
- Native (ARM) uygulamalar ve native servisler çalıştırılmaz, yalnızca mimari ve kütüphane bağımlılıkları raporlanır.
- Uygulama kendi paketinin dışındaki bir adrese geçerse (örneğin `http://127.0.0.1:8088/host`) webOS köprüsü o sayfada olmaz ve loglar orada durur.
- Luna cevapları ve izin tablosu belgelere ve topluluk bilgisine dayanır. Gerçek firmware ile farklar olabilir.
- macOS sürümü imzalı değildir. İlk açılışta macOS uygulamayı engeller: Sistem Ayarları > Gizlilik ve Güvenlik bölümünde **Yine de Aç** seçilir.

## Geliştirme

Gereksinimler: Node 22, Rust stable ve [Tauri'nin sistem paketleri](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev      # geliştirme
npx vitest run         # arayüz ve servis testleri
cd src-tauri && cargo test
npm run tauri build    # paket
```

Motorların indirilip açıldığını kontrol etmek için:

```sh
cd src-tauri
WEBOS_LAB_ENGINE_SMOKE=5,6,26 cargo test engine_smoke -- --ignored --nocapture
```

`main` dalında `src-tauri/tauri.conf.json` içindeki sürüm yükseltildiğinde GitHub Actions üç işletim sistemi için yeni bir release yayınlar. Aynı iş akışı Windows ve Linux'ta her motoru indirip açıldığını da kontrol eder.

## Yapı

- `src-tauri/src/ipk.rs`: .ipk açma ve `appinfo.json` kontrolü
- `src-tauri/src/elf.rs`: native ikili dosya analizi
- `src-tauri/src/profiles.rs`: webOS sürümleri ve TV profilleri
- `src-tauri/src/luna.rs`: izin kuralları, ACG ve sahte Luna servisleri
- `src-tauri/src/services.rs`, `src-tauri/resources/service-host.cjs`: uygulamanın JS servislerini Node.js'te çalıştırma
- `src-tauri/src/chromium.rs`: motor indirme ve başlatma
- `src-tauri/src/server.rs`: uygulamayı sunan ve köprüyü ekleyen yerel sunucu
- `src-tauri/resources/bridge.js`: TV penceresinde çalışan ES5 köprüsü
- `src/compat.ts`: uyumluluk taraması
- `src/main.ts`: arayüz

## Lisans

MIT
