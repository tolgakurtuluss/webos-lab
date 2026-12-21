# webOS Lab

LG webOS TV uygulamalarını bilgisayarda, her webOS sürümünün kendi tarayıcı motoruyla ve farklı TV yetki profilleriyle test etmek için masaüstü uygulaması. Windows, macOS ve Linux'ta çalışır (Tauri 2).

*English summary: a desktop lab for LG webOS TV apps. Open an .ipk, pick a webOS version and a TV profile (retail, Developer Mode, rooted), and the app runs in the Chromium build that version ships, with simulated Luna services, a permission matrix and a log viewer.*

## Ne yapar

- **.ipk veya klasör açma:** Paketi açar, `appinfo.json` dosyasını kontrol eder (zorunlu alanlar, id biçimi, sürüm, ikonlar, webOS 26 için `requiredACG`), servisleri ve native ikili dosyaları listeler.
- **Sürüme göre çalıştırma:** Web uygulamasını seçilen webOS sürümünün Chromium sürümüyle açar. Motorlar ilk kullanımda Chromium'un herkese açık snapshot deposundan indirilir. İstersen bir sürüm için kendi tarayıcını gösterebilirsin.
- **Sahte Luna servisleri:** `PalmServiceBridge`, `webOS.service.request` ve `PalmSystem` uygulamanın içine eklenir. Sık kullanılan servisler (bağlantı, sistem bilgisi, cihaz kimliği, ses, uygulama yöneticisi, db8, bildirim, ayarlar, saat, güç) gerçeğe yakın cevap verir. Her cevabı Mocks sekmesinden değiştirebilirsin.
- **Uygulamanın kendi servisleri:** Paketteki JavaScript servisleri (`usr/palm/services/...`) bilgisayardaki Node.js ile gerçekten çalışır ve uygulamanın bu servise yaptığı çağrılar gerçek koda gider. Servisin `webos-service` üzerinden yaptığı çağrılar da sahte Luna'dan geçer. Güvenlik için servislerin bilgisayarda program başlatması ve süreçlere sinyal göndermesi engellenir ve loglanır; izin vermek için `WEBOS_LAB_ALLOW_EXEC=1` ayarlanır (TV'deki ARM programları zaten bilgisayarda çalışmaz). Node.js kurulu değilse servis çağrıları "no mock" olarak görünür.
- **TV klasör yolu:** Uygulama TV'deki kurulum yolundan açılır (`/media/developer/apps/usr/palm/applications/<id>/`, retail profilde `/media/cryptofs/...`). `location.pathname` ile kendi klasörünü bulan uygulamalar TV'deki yolu görür.
- **HDMI ve yayın girişleri:** `ext://hdmi:1` gibi TV girişleri bilgisayarda yoktur; yerlerinde renk çubuklu test deseni gösterilir.
- **TV profilleri ve yetkiler:** Retail (mağaza kurulumu), Developer Mode ve Rooted (Homebrew Channel). Permissions sekmesindeki tabloda her servis için profil başına izin ver, reddet veya "servis yok" seçilir. Reddedilen çağrılar TV'deki gibi `Denied method call` hatası döner. Rooted profilde `org.webosbrew.hbchannel.service` vardır ve `luna-send` komutları kuralları aşar.
- **ACG kontrolü:** webOS 26 seçiliyken `requiredACG` tanımlıysa, listede olmayan bir izin grubuna ait çağrı reddedilir.
- **Kumanda:** Ok tuşları, OK, Back (461) ve renkli tuşlar (403–406). TV penceresinde Esc ve Backspace Back, F1–F4 renkli tuşlardır.
- **Loglar:** console, hata, ağ (XHR/fetch), Luna, sistem ve motor logları. Seviye, kaynak, sürüm ve profile göre süzülür, JSON veya metin olarak dışa aktarılır.
- **Uyumluluk taraması:** Tüm JavaScript dosyalarını ve satır içi scriptleri ayrıştırır, kullanılan dil özelliklerini her webOS sürümünün motoruyla karşılaştırır. Sözdizimi sonuçları kesindir, API sonuçları isme dayalı ipucudur.
- **DevTools:** Çalışan uygulama için Chromium'un kendi geliştirici araçlarını açar.

## webOS sürümleri ve motorlar

| webOS TV | Model yılı | Motor | Bu uygulamada |
| --- | --- | --- | --- |
| 1.x, 2.x | 2014, 2015 | WebKit | Yalnızca uyumluluk taraması (eski WebKit çalıştırılamıyor) |
| 3.x | 2016–2017 | Chromium 38 | Windows ve Linux |
| 4.x | 2018 | Chromium 53 | Hepsi |
| 5.x | 2020 | Chromium 68 | Hepsi |
| 6.x | 2021 | Chromium 79 | Hepsi |
| 22 | 2022 | Chromium 87 | Hepsi |
| 23 | 2023 | Chromium 94 | Hepsi |
| 24 | 2024 | Chromium 108 | Hepsi |
| 25 | 2025 | Chromium 120 | Hepsi |
| 26 | 2026 | Chromium 132 | Hepsi, ACG kontrolüyle |

Apple Silicon Mac'te Chromium 92'den eski motorlar Rosetta ile çalışır. Chromium 38 macOS'ta hiç çalışmaz.

Linux'ta webOS 3 ve 4 motorları (Chromium 38 ve 53) güncel dağıtımlarda açılmaz: `libgconf-2` kaldırıldığı için yüklenmezler, kütüphane bulunsa da sistemdeki GTK ve HarfBuzz ile çakışıp çökerler (Ubuntu 24.04'te denendi). Bu sürümler için Windows kullanılabilir; uyumluluk taraması her sürümde çalışır.

## Komut satırı

Uygulama bir paketi açılışta yükleyip doğrudan çalıştırabilir. Logları JSON satırları olarak bir dosyaya da yazabilir:

```sh
webos-lab --version 24 --profile root --launch --log-file logs.jsonl app.ipk
```

`--version`: `3`, `4`, `5`, `6`, `22` ile `26` arası. `--profile`: `retail`, `devmode` veya `root`. `--params`: başlatma parametreleri (JSON).

Paketin özetini (uygulamalar, appinfo kontrolü, servisler, native ikili dosyaların mimarisi ve kütüphaneleri) JSON olarak yazıp kapanmak için:

```sh
webos-lab --report rapor.json app.ipk
```

## Sınırlar

- Bu bir simülasyondur, TV'nin yerine geçmez. DRM, donanım video çözücüleri, TV performansı ve bellek sınırı taklit edilmez.
- Native (ARM) uygulamalar ve native servisler çalıştırılmaz, yalnızca mimari ve kütüphane bağımlılıkları raporlanır.
- Homebrew Channel'ın `exec` komutları rooted profilde de çalıştırılmaz, yalnızca loglanır.
- Uygulama kendi paketinin dışındaki bir adrese (örneğin `http://127.0.0.1:8088/host`) geçerse webOS köprüsü o sayfada yoktur ve loglar orada durur.
- Luna cevapları ve izin tablosu belgelere ve topluluk bilgisine dayanır. Gerçek firmware ile farklılık olabilir.
- macOS sürümü imzalı değildir. İlk açılışta macOS uygulamayı engeller: Sistem Ayarları > Gizlilik ve Güvenlik bölümünde "Yine de Aç" seçilir.

## İndirme

[Releases](../../releases) sayfasından:

- Windows: `.msi` veya `-setup.exe`
- macOS (Apple Silicon ve Intel): `.dmg`
- Linux: `.AppImage` veya `.deb`

## Geliştirme

Gereksinimler: Node 22, Rust stable ve [Tauri'nin sistem paketleri](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev      # geliştirme
npx vitest run         # arayüz testleri
cd src-tauri && cargo test
npm run tauri build    # paket
```

`main` dalında `src-tauri/tauri.conf.json` içindeki sürüm yükseltildiğinde GitHub Actions üç işletim sistemi için yeni bir release yayınlar.

## Yapı

- `src-tauri/src/ipk.rs`: .ipk açma ve `appinfo.json` kontrolü
- `src-tauri/src/elf.rs`: native ikili dosya analizi
- `src-tauri/src/profiles.rs`: webOS sürümleri ve TV profilleri
- `src-tauri/src/luna.rs`: izin kuralları, ACG ve sahte Luna servisleri
- `src-tauri/src/chromium.rs`: motor indirme ve başlatma
- `src-tauri/src/server.rs`: uygulamayı sunan ve köprüyü ekleyen yerel sunucu
- `src-tauri/src/services.rs` ve `src-tauri/resources/service-host.cjs`: uygulamanın JS servislerini Node.js'te çalıştırma
- `src-tauri/resources/bridge.js`: TV içinde çalışan ES5 köprüsü
- `src/compat.ts`: uyumluluk taraması
- `src/main.ts`: arayüz

## Lisans

MIT
