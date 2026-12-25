//! Documents that the teams wrote before the day started.

use super::TODAY;
use crate::{ConversationId, DocHome, MemberId, Moment, ProjectId, Workspace};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const PORTAL: ProjectId = ProjectId(1);
const BIMA: MemberId = MemberId(1);
const RANI: MemberId = MemberId(2);
const DEWI: MemberId = MemberId(3);
const AGUS: MemberId = MemberId(6);
const MAYA: MemberId = MemberId(7);

const PLAN_TITLE: &str = "Rencana peluncuran gudang Cikarang";
const FIRST_PLAN: &str = "# Tujuan
Gudang Cikarang memakai versi baru mulai *26 Januari*.

# Sebelum hari pertama
- [ ] Uji coba pencarian rak bersama tim gudang
- [ ] Label rak blok A sampai C dicetak ulang

# Siapa mengerjakan apa
- @Dewi: tampilan penerimaan barang
- @Yohanes: printer label";
const PLAN: &str = "# Tujuan
Gudang Cikarang memakai versi baru mulai *26 Januari*. Semua penerimaan barang dicatat lewat aplikasi, tidak lagi di kertas.

# Sebelum hari pertama
- [x] Label rak blok A sampai C dicetak ulang
- [ ] Uji coba pencarian rak bersama tim gudang (PG-214)
- [ ] Printer label tersambung di pintu 2 dan 3 (PG-209)
- [ ] Setiap koordinator sif sudah mencoba sendiri

# Hari pertama
1. Mulai jam 7.30, satu jam sebelum truk pertama.
2. Dua orang mencatat manual sebagai cadangan sampai jam 12.
3. Ringkasan masalah dikirim ke kanal ini jam 17.

> Kalau scanner berhenti lebih dari 10 menit, kembali ke catatan manual dan kabari @Rani.

# Siapa mengerjakan apa
- @Dewi: tampilan penerimaan barang
- @Yohanes: printer label dan izin akses vendor
- @Maya: materi untuk tim lapangan";

const SCANNER: &str = "Tempel lembar ini di setiap pintu.

## Kalau scanner tidak membaca kode
1. Bersihkan kaca depannya dengan kain kering.
2. Tahan tombol kuning selama lima detik.
3. Pindai kode uji di bawah meja.

## Kode uji
```
CKR-UJI-001
```

Masih tidak bisa? Tulis di #bantuan-it dan sebutkan nomor scannernya.";

const WORDS: &str = "# Cara menulis di layar gudang
- Pakai kata kerja: \u{201c}Simpan perubahan\u{201d}, bukan \u{201c}Submit\u{201d}.
- Satu layar, satu tugas.
- Angka selalu dengan satuannya: *12 dus*, bukan 12.

# Ukuran
Teks jumlah paling kecil 20 piksel, karena dibaca dari jarak satu meter.";

const MEETING: &str = "# Keputusan
- Tanggal peluncuran tetap 26 Januari.
- Stok opname tidak ditunda.

# Tindak lanjut
- [x] Kirim jadwal baru ke semua koordinator
- [ ] Hitung ulang kebutuhan scanner untuk Surabaya
- [ ] Siapkan data stok awal";

pub(super) fn set_docs(data: &mut Workspace) {
    let day = |ago, hour, minute| Moment::new(TODAY - ago, hour, minute);
    let launch = DocHome::Channel(LAUNCH);
    // Everyone here is in the channel, so nothing is left out.
    if let Some(plan) = data.create_doc_by(launch, PLAN_TITLE, FIRST_PLAN, (BIMA, day(6, 9, 30))) {
        let middle = PLAN.replace("- [x] Label", "- [ ] Label");
        data.write_doc_by(plan, PLAN_TITLE, &middle, (RANI, day(3, 14, 5)));
        data.write_doc_by(plan, PLAN_TITLE, PLAN, (AGUS, day(1, 10, 40)));
        let question = "Apakah dua orang cukup? Minggu lalu tiga truk datang bersamaan.";
        let two_people = Some(8);
        if let Some(asked) = data.comment_doc_by(plan, two_people, question, (AGUS, day(1, 10, 44)))
        {
            let answer = "Saya bisa ikut sampai jam 12, jadi bertiga.";
            data.answer_doc_comment_by(plan, asked, answer, (RANI, day(1, 11, 2)));
        }
        let praise = "Sudah jelas. Saya bagikan ke tim lapangan sore ini.";
        data.comment_doc_by(plan, None, praise, (MAYA, day(1, 13, 15)));
    }
    data.create_doc_by(
        launch,
        "Kalau scanner bermasalah",
        SCANNER,
        (AGUS, day(4, 8, 20)),
    );
    let design = DocHome::Channel(DESIGN);
    data.create_doc_by(
        design,
        "Gaya tulisan layar gudang",
        WORDS,
        (MAYA, day(2, 15, 30)),
    );
    data.create_doc_by(
        DocHome::Project(PORTAL),
        "Rapat mingguan portal gudang",
        MEETING,
        (DEWI, day(2, 10, 0)),
    );
    for (chat, project) in [(LAUNCH, PORTAL), (DESIGN, ProjectId(2))] {
        if let Some(chat) = data.conversation_mut(chat) {
            chat.project = Some(project);
        }
    }
}
