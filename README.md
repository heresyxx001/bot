# Arc Quest Monitor Bot

Bot pemantau kontribusi/quest komunitas **Arc Network**
([community.arc.network](https://community.arc.network/home/contributors/contribution-rules)).

> **Filosofi.** Bot ini *tidak* mengerjakan quest untuk Anda dan *tidak*
> berinteraksi dengan akun Anda. Ia hanya **memantau halaman publik**, men-deteksi
> item baru, lalu mengirim **notifikasi instan ke Telegram** sehingga Anda bisa
> mengerjakannya manual sebelum hilang. Ini menjaga akun Anda tetap "genuine"
> di mata sistem anti-Sybil program reward.

---

## Cara kerja

```
   ┌──────────────┐   poll tiap 10m   ┌───────────────┐    diff vs   ┌──────────┐
   │  GitHub      │ ────────────────▶ │  Playwright   │ ──────────▶  │ state.   │
   │  Actions cron│                   │  scraper      │              │ json     │
   └──────────────┘                   └───────────────┘              └────┬─────┘
                                                                          │ new?
                                                                          ▼
                                                              ┌────────────────────┐
                                                              │ Telegram bot push  │
                                                              └────────────────────┘
```

1. **Scraper** (`arc_monitor/scraper.py`) — Playwright headless Chromium membuka
   halaman target, menunggu SPA hydrate, lalu mengekstrak heading / list-item /
   tombol yang mengandung kata kunci quest (`quest`, `task`, `reward`, `earn`,
   `deadline`, dst).
2. **Storage** (`arc_monitor/storage.py`) — fingerprint setiap item disimpan di
   `data/state.json` (di-commit otomatis tiap run via GitHub Actions).
3. **Diff** — item baru = fingerprint yang belum pernah ada di state.
4. **Notifier** (`arc_monitor/notifier.py`) — kirim ke Telegram via Bot API.

---

## Setup

### 1. Buat Telegram Bot

1. Chat [@BotFather](https://t.me/BotFather) → `/newbot` → ikuti instruksi → simpan **token**.
2. Kirim pesan apapun ke bot baru Anda (supaya bot bisa balik PM).
3. Buka di browser: `https://api.telegram.org/bot<TOKEN>/getUpdates` → ambil `chat.id`.

### 2A. Jalankan lokal (test)

```bash
git clone https://github.com/heresyxx001/bot.git
cd bot
python -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt
python -m playwright install chromium

cp .env.example .env
# Edit .env, isi TELEGRAM_BOT_TOKEN dan TELEGRAM_CHAT_ID

python -m arc_monitor.main
```

Run pertama akan **baseline** (mendaftarkan semua item yang ada saat ini sebagai
"sudah dilihat") tanpa mengirim notifikasi. Run berikutnya hanya kirim item baru.

Override baseline dengan `NOTIFY_ON_FIRST_RUN=true` di `.env` untuk melihat
contoh output sekaligus.

### 2B. Jalankan otomatis di GitHub Actions (gratis)

1. Push repo ini ke GitHub.
2. **Settings → Secrets and variables → Actions**:
   - **Secrets**: `TELEGRAM_BOT_TOKEN`, `TELEGRAM_CHAT_ID`
   - **Variables** (opsional): `ARC_TARGET_URLS`, `NOTIFY_ON_FIRST_RUN`
3. **Actions** tab → enable workflows → bot mulai jalan tiap 10 menit.

GitHub Actions akan:
- jalankan `python -m arc_monitor.main`
- commit `data/state.json` yang ter-update kembali ke repo (pesan `[skip ci]`
  agar tidak memicu workflow lain).

---

## Konfigurasi

Semua via environment variable — lihat [`.env.example`](./.env.example).

| Variabel | Default | Keterangan |
|---|---|---|
| `TELEGRAM_BOT_TOKEN` | — | **wajib** |
| `TELEGRAM_CHAT_ID` | — | **wajib** |
| `ARC_TARGET_URLS` | contribution-rules + architects opportunities | URL yang dipantau, pisah koma |
| `STATE_FILE` | `data/state.json` | path snapshot |
| `NOTIFY_ON_FIRST_RUN` | `false` | kirim notifikasi saat run pertama |
| `HEADLESS` | `true` | set `false` untuk debug visual |
| `PAGE_TIMEOUT_MS` | `45000` | timeout muat halaman |

### Menambah halaman pantau

Edit `ARC_TARGET_URLS` (env / GitHub Variables), pisahkan dengan koma:

```
ARC_TARGET_URLS=https://community.arc.network/home/contributors/contribution-rules,https://community.arc.network/en/public/resources/architects-contribution-opportunities,https://community.arc.network/some/other/page
```

### Menyesuaikan kata kunci deteksi

Daftar `QUEST_KEYWORDS` ada di `arc_monitor/scraper.py`. Sengaja
*over-inclusive* — lebih baik dapat false positive (tinggal abaikan) daripada
miss quest beneran.

---

## Batasan & catatan etis

- Bot ini **read-only** terhadap halaman publik. Ia tidak login, tidak
  mengisi form, tidak mengklaim reward.
- Pengerjaan quest **harus dilakukan manual** oleh Anda — bot hanya
  memberitahu kapan ada quest baru.
- Frekuensi polling default 10 menit. Jangan turunkan ke detik/menit
  tunggal — itu membebani server tanpa manfaat dan bisa kena rate limit.
- Jika halaman berubah struktur HTML-nya secara besar, ekstraktor mungkin
  perlu disesuaikan (`_extract_items` di `scraper.py`).

---

## Struktur project

```
.
├── arc_monitor/
│   ├── __init__.py
│   ├── config.py        # env loader
│   ├── scraper.py       # Playwright + BS4 ekstraktor
│   ├── storage.py       # state.json load/save/diff
│   ├── notifier.py      # Telegram client
│   └── main.py          # entry point
├── .github/workflows/
│   └── monitor.yml      # cron tiap 10 menit
├── data/                # state.json di-commit otomatis
├── requirements.txt
├── .env.example
├── .gitignore
└── README.md
```

---

## Lisensi

MIT — gunakan dengan bertanggung jawab.
