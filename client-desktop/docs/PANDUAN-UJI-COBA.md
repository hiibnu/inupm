# Panduan uji coba inupm

Panduan ini menemani Anda mencoba inupm sendirian untuk pertama kali. Mulailah dari [Memulai](#memulai) dan [Tur 10 menit](#tur-10-menit). Setelah itu, bagian lain boleh dibaca dalam urutan apa pun.

Sebagian besar panduan ini memakai akun contoh **Bima Saputra**, Product Manager sekaligus Pemilik ruang kerja **Arunika Logistik**. Semua orang, pesan, dan tugas di dalamnya adalah contoh.

Kata yang dicetak **tebal** sama persis dengan yang tertulis di layar. Beberapa tombol hanya berupa ikon. Namanya muncul saat penunjuk diam di atasnya.

## Daftar isi

- [Memulai](#memulai)
- [Tur 10 menit](#tur-10-menit)
- [Pesan dan utas](#pesan-dan-utas)
- [Dokumen dan file](#dokumen-dan-file)
- [Tugas dan tampilan proyek](#tugas-dan-tampilan-proyek)
- [Target dan persetujuan](#target-dan-persetujuan)
- [Inbox dan notifikasi](#inbox-dan-notifikasi)
- [Panggilan dan rapat](#panggilan-dan-rapat)
- [Kantor virtual](#kantor-virtual)
- [Pencarian dan Cmd+K](#pencarian-dan-cmdk)
- [Perintah garis miring dan otomatisasi](#perintah-garis-miring-dan-otomatisasi)
- [Akun, peran, dan ruang kerja](#akun-peran-dan-ruang-kerja)
- [Pengaturan dan tampilan](#pengaturan-dan-tampilan)
- [Penyimpanan dan membuka ulang](#penyimpanan-dan-membuka-ulang)
- [Pintasan yang paling berguna](#pintasan-yang-paling-berguna)
- [Yang masih simulasi dan batasnya](#yang-masih-simulasi-dan-batasnya)
- [Melaporkan masalah](#melaporkan-masalah)

## Memulai

Anda perlu macOS dan Rust 1.100 atau lebih baru. Xcode tidak diperlukan. Periksa versi Rust dengan `rustc --version`.

1. Buka Terminal, lalu masuk ke folder `client-desktop` di dalam proyek inupm dengan `cd`.
2. Jalankan perintah ini:

   ```bash
   cargo run --release
   ```

3. Tunggu sampai jendela inupm terbuka dengan layar **Masuk ke inupm**.
4. Di bawah kartu, klik `bima.saputra@arunika.example`. Itu akun contoh yang sudah terdaftar.
5. Ketik `123456` sebagai kode. Tidak ada email yang dikirim.
6. Pilih **Arunika Logistik**. Aplikasi terbuka di kanal **peluncuran-q1**.

Layar masuk hanya muncul pada pembukaan pertama, setelah Anda keluar dari akun, atau kalau data tersimpan tidak bisa dibaca. Kalau Anda sudah punya data dari versi sebelumnya, aplikasi langsung terbuka seperti biasa.

Build pertama perlu beberapa menit. Di Mac M1 Pro waktunya 8 menit 17 detik, diukur dengan dua proses saja dan saat komputer sibuk mengerjakan hal lain. Paket Rust sudah terunduh waktu itu, jadi tambahkan waktu unduh bila komputer Anda belum memilikinya. Berikutnya aplikasi terbuka jauh lebih cepat, selama kodenya tidak berubah.

Biarkan Terminal tetap terbuka selama mencoba. Tutup aplikasi dengan Cmd+Q.

### Tempat data disimpan

Data ada di `~/Library/Application Support/inupm` di komputer Anda. Tidak ada yang dikirim keluar.

### Mencoba tanpa menyentuh data tersimpan

Pakai folder lain lewat `INUPM_DATA`:

```bash
INUPM_DATA="$HOME/inupm-coba" cargo run --release
```

Folder itu dibuat sendiri dan dimulai dari layar masuk, dengan data contoh. Data di tempat biasa tidak berubah. Pakai perintah yang sama untuk melanjutkan percobaan.

### Mengulang dari data contoh

1. Tekan Cmd+, lalu pilih **Sistem**.
2. Gulir ke **Data**, lalu klik **Kembalikan data contoh…**
3. Klik **Ganti dengan contoh**. Muncul kabar **Data contoh sudah kembali.**

Hanya akun contoh Bima Saputra yang kembali ke awal. Akun lain yang Anda buat tidak berubah. Kalau ada akun lain, tanggal di aplikasi juga tidak mundur, jadi sebagian tugas contoh bisa tampak terlambat.

Data sebelumnya tetap ada sebagai salinan di folder data dan bisa diimpor lagi.

## Tur 10 menit

Tur ini menunjukkan alur utama: pesan menjadi tugas, tugas berjalan di papan, dan obrolan ikut berubah.

1. Di **peluncuran-q1**, tulis `Label rak untuk pintu 4 belum dicetak.` lalu tekan Enter.
   Pesan muncul di bawah. Beberapa detik kemudian seorang rekan memberi jempol.
2. Arahkan penunjuk ke pesan itu. Klik **…** (**Tindakan lain**), lalu **Jadikan tugas…**
   Formulir terbuka dengan judul yang sudah terisi.
3. Klik **Buat tugas**.
   Muncul kabar **PG-221 dibuat**. Di bawah pesan ada kartu tugas berstatus **Belum mulai**. Nomornya bisa berbeda kalau Anda sudah membuat tugas lain.
4. Di sidebar, klik proyek **Portal gudang**, lalu pilih **Papan** di kanan atas.
   Kartu baru ada di kolom **Belum mulai**.
5. Seret kartu itu ke kolom **Dikerjakan**.
   Kartu pindah dan jumlah di kepala kolom berubah.
6. Klik kanal **peluncuran-q1** lagi.
   Kartu di bawah pesan sekarang bertuliskan **Dikerjakan**. Pesan dan papan memakai tugas yang sama.
7. Klik **Kantor** di kanan atas.
   Anda melihat denah **Lantai 2, Jakarta** dengan karakter Anda di mejanya.
8. Jalan dengan W, A, S, D atau tombol panah. Tekan H untuk kembali ke meja.
9. Setelah duduk, tekan E.
   Anda menyapa orang di dekat Anda. Rani membalas lambaian.
10. Klik **Kerja** untuk kembali ke obrolan.

## Pesan dan utas

### Menulis dan mengubah

1. Di **peluncuran-q1**, ketik `@Rani apakah label rak sudah datang?` lalu kirim.
   Saat mengetik `@`, daftar nama muncul. Pilih dengan panah dan Enter. Rani terlihat mengetik, lalu menjawab.
2. Dengan kolom pesan kosong, tekan panah atas.
   Pesan terakhir Anda bisa diubah. Klik **Simpan** atau **Batal**.
3. Klik ikon **Emoji**.
   Panel terbuka dengan tab **Emoji** dan **GIF**. Anda juga bisa mengetik `:truk` langsung di pesan.
4. Klik ikon **Format teks** untuk **Tebal**, **Miring**, **Coret**, **Kode**, dan daftar.
5. Ketik `@kanal rapat dimulai` lalu tekan Enter.
   Aplikasi bertanya dulu. Pilih **Kirim ke 11 orang** atau **Batal**.

### Tindakan pada pesan

1. Arahkan penunjuk ke sebuah pesan, lalu klik **Beri reaksi** dan pilih emoji.
2. Klik **…** dan coba **Sematkan**, **Simpan untuk nanti**, atau **Teruskan…**
   Pesan yang disimpan ada di **Disimpan**, di sisi kiri.
3. Cari pesan Anda "Saya bagikan ringkasannya sebelum makan siang."
   Pesan contoh ini sengaja **Belum terkirim**. Klik **Coba lagi** untuk mengirimnya.

### Utas

1. Gulir ke atas sampai pesan Rani tentang alur penerimaan barang. Klik **4 balasan**.
   Utas terbuka di panel kanan.
2. Tulis `Baik, saya coba siang ini.` lalu kirim.
   Agus Wijaya menjawab beberapa detik kemudian. Pilihan **Kirim juga ke #peluncuran-q1** menampilkan balasan di kanal juga.
3. Klik **Utas** di sidebar.
   Semua utas yang Anda ikuti terkumpul di sini.

### Kirim nanti dan draf

1. Tulis pesan, lalu klik ikon jam **Kirim nanti** dan pilih **Besok 09.00**.
   Baris di atas kolom pesan memberi tahu jadwalnya.
2. Klik **Draf** di sidebar.
   Draf dan pesan terjadwal ada di sini, termasuk draf untuk Siti Nurhaliza Ramadhani.

### Kanal dan pesan langsung

1. Tekan Cmd+Shift+L untuk **Telusuri kanal**. Gabung ke **#olahraga-bareng**.
   Kanal itu masuk ke sidebar.
2. Klik **+** di samping **Kanal**, lalu **Buat kanal…** untuk membuat kanal sendiri.
3. Tekan Cmd+N, pilih satu orang atau lebih, lalu klik **Mulai obrolan**.
4. Arahkan penunjuk ke **operasional** di sidebar, klik **…**, lalu **Buka berdampingan**.
   Dua obrolan tampil bersebelahan. **Buka di jendela baru** ada di menu yang sama.

## Dokumen dan file

1. Di **peluncuran-q1**, klik tab **Dokumen**, lalu **Rencana peluncuran gudang Cikarang**.
   Dokumen terbuka dengan 2 komentar terbuka pada barisnya.
2. Pada komentar, tulis jawaban lewat **Balas**, atau klik **Tandai selesai**.
3. Klik **Ubah**. Tekan Enter, tulis satu baris, lalu klik **Selesai**.
   Baris baru langsung terlihat.
4. Klik ikon **Riwayat versi**.
   Versi lama tampil dengan waktu dan penulisnya.
5. Kembali ke daftar, lalu klik **Dokumen baru**.
   Halaman kosong terbuka dan siap ditulisi. Tombol **Judul bagian**, **Kotak centang**, dan **Kutipan** ada di bagian bawah.
6. Klik tab **File**.
   Ada **jadwal-sif.csv**. Kliknya membuka file di aplikasi lain di Mac Anda, misalnya Numbers.
7. Buka kanal **desain**, lalu klik gambar **kemasan.svg** di obrolan.
   Penampil gambar terbuka di dalam inupm. Tekan Escape untuk menutup.
8. Klik ikon klip **Lampirkan file** untuk mengirim file Anda sendiri.

## Tugas dan tampilan proyek

### Melihat proyek

1. Klik **Portal gudang** di sidebar.
2. Di kanan atas, coba **Ringkasan**, **Daftar**, **Papan**, **Kalender**, dan **Linimasa**.
   Isinya tetap sama, hanya cara melihatnya yang berubah. Kalau panel kanan terbuka, kelima pilihan itu menjadi satu menu.
3. Klik **Semua tugas** di samping nama proyek, lalu pilih **Minggu ini per orang**.
   Tampilan tersimpan ini menyaring dan mengelompokkan tugas.
4. Klik **Filter** dan pilih, misalnya, **Prioritas**.
5. Klik ikon **Pengaturan proyek**.
   Di sini ada **Status**, **Isian**, dan **Templat**.

### Bekerja dengan satu tugas

1. Tekan Cmd+K, ketik `PG-214`, lalu Enter.
   Panel tugas terbuka dengan deskripsi, subtugas, langkah, komentar, dan riwayat.
2. Ubah **Status** menjadi **Menunggu tinjauan**.
   Perubahan itu tercatat di **Riwayat**.
3. Centang satu langkah, lalu tulis komentar di bawah.
4. Gulir ke bawah dan klik **Bagikan ke obrolan…**
   Kartu tugas bisa dikirim ke kanal atau orang.
5. Klik **Tugas** di sisi kiri.
   Tugas Anda dari semua proyek dikelompokkan, mulai dari **Terlambat** sampai **Tanpa tenggat**.

### Membuat tugas

1. Di proyek, klik **Tugas baru**. Isi judul, lalu klik **Buat tugas**.
2. Serahkan tugas itu ke Rani Anggraini lewat **Dipegang**.
   Biasanya ia memberi komentar tidak lama kemudian.

### Membuat dan mengarsipkan proyek

1. Klik **+** di samping **Proyek** di sidebar, lalu **Buat proyek…**
   Tulis nama, misalnya `Gudang Bekasi`. **Kode tugas** terisi sendiri dan boleh diganti sekarang, tetapi tidak setelah proyek dibuat.
2. Klik **Buat proyek**.
   Proyek kosong terbuka. **Buat tugas pertama…** membuka formulir tugas.
3. Klik ikon **Pengaturan proyek**. Di bagian bawah ada **Ubah nama…** dan **Arsipkan**.
4. Klik **Arsipkan**.
   Proyek hilang dari daftar pilihan dan isinya hanya bisa dibaca. **Buka lagi** mengembalikannya. Dari sidebar, proyek itu ada di **+**, lalu **Proyek diarsipkan**.

### Melihat semua proyek sekaligus

1. Klik ikon daftar **Semua proyek** di samping **Proyek** di sidebar.
   Setiap baris menampilkan klien, kategori, kesehatan, tenggat, dan jumlah tugas yang selesai dan terlambat.
2. Klik **Lewat tenggat**.
   Hanya proyek yang melewati tenggatnya dan belum selesai yang tersisa.
3. Klik **Aktif**, lalu **Semua kategori**, dan pilih **Produk digital**.
   Dua proyek tersisa, dan angka di setiap pilihan ikut menyesuaikan.
4. Klik ikon pensil di salah satu baris. Isi **Klien** dan **Kategori**, pilih **Tenggat** dan **Kesehatan proyek**, lalu klik **Simpan**.
   Kategori yang sudah dipakai proyek lain muncul di bawah isiannya dan bisa langsung diklik.
   Baris itu langsung berubah, dan keterangan yang sama muncul di atas **Ringkasan** proyek.

### Anggota proyek

1. Klik kanan sebuah proyek di sidebar, lalu pilih **Anggota proyek…**.
   Orang yang masih memegang tugas di proyek itu sudah terpilih.
2. Nyalakan **Hanya anggota proyek**, lalu klik **Simpan**.
   Ikon proyek berubah menjadi gembok, dan keterangan **Hanya anggota** muncul di bawah namanya.
3. Di ruang kerja pada server, minta anggota yang tidak terpilih membuka aplikasinya.
   Proyek itu hilang dari sidebar mereka. Pemilik dan admin tetap melihatnya.
4. Pilih seorang tamu sebagai anggota proyek, lalu minta tamu itu membuka salah satu tugasnya.
   Tamu bisa menulis komentar, tetapi tidak bisa mengubah tugas atau dokumen.

### Menyalin laporan proyek

1. Buka sebuah proyek, pilih **Ringkasan**, lalu klik **Salin laporan**.
   Muncul kabar bahwa laporan disalin.
2. Tempel di email atau obrolan.
   Isinya detail proyek, kemajuan, dan tugas yang terblokir, terlambat, atau jatuh tempo minggu ini. Di ruang kerja pada server, catatan status terakhir ikut di bagian bawah.

### Catatan status proyek

Hanya ada di ruang kerja pada server.

1. Buka sebuah proyek, pilih **Ringkasan**, lalu klik **Catatan status**.
   Riwayatnya terbuka di panel kanan, yang terbaru di atas.
2. Klik **Tulis catatan…**, pilih **Berisiko**, tulis catatannya, lalu klik **Simpan catatan**.
   Catatan itu muncul, dan kesehatan proyek ikut menjadi **Berisiko**.
3. Arahkan kursor ke catatan Anda, lalu klik ikon tempat sampah.
   Catatan hilang, dan **Urungkan** mengembalikannya. Catatan orang lain tidak bisa dihapus.

## Target dan persetujuan

### Target

1. Klik **Target** di sidebar.
   Ada empat target untuk Q1 2027, masing-masing dengan kemajuannya.
2. Klik **Tim produk merilis perubahan kecil lebih sering**, lalu **Beri kabar…**
3. Pilih **Sesuai rencana**, isi angka terbaru, lalu klik **Simpan kabar**.
   Keterangan **Belum ada kabar** pada target itu berganti.
4. Klik **Target baru** untuk membuat target sendiri.

### Persetujuan

1. Klik **Persetujuan** di sidebar.
   Tiga permintaan **Menunggu Anda**.
2. Buka **Dua scanner cadangan untuk pintu 3**, lalu klik **Setujui**.
   Permintaan itu sekarang **Menunggu Hendra**, karena penyetujunya bergiliran. **Urungkan** membatalkannya.
3. Buka permintaan lain dan klik **Tolak**.
   Anda perlu menulis alasannya dulu.
4. Klik **Permintaan baru**, lalu pilih **Lainnya**. Tulis yang perlu disetujui, pilih Rani Anggraini, dan klik **Kirim permintaan**.
   Beberapa detik kemudian Rani menjawab. Kadang jawabannya penolakan.
5. Buat permintaan lagi, dan kali ini klik **Lampirkan file** sebelum mengirim.
   Filenya tampil di panel permintaan itu. Satu permintaan memuat paling banyak 10 file.

### Cuti

1. Klik **Permintaan baru** dan biarkan **Cuti** terpilih.
   Di bawah tanggal tampil jumlah hari kerja dan sisa cuti tahunan Anda.
2. Pilih **Sakit**, **Izin**, atau **Tanpa gaji**.
   Sisa cuti tahunan hilang, karena jenis itu tidak memakai jatah.
3. Kirim satu permintaan, lalu minta cuti lagi pada tanggal yang sama.
   Permintaan kedua ditolak, karena tanggalnya sudah terpakai.
4. Gulir halaman **Persetujuan** ke bawah.
   **Yang cuti 30 hari ke depan** hanya berisi cuti yang sudah disetujui.
5. Sebagai pemilik atau admin, buka **Pengaturan**, lalu **Hari libur**, dan klik **Tambah hari libur…**
   Hari itu tidak lagi dihitung sebagai hari kerja saat seseorang meminta cuti.
6. Buka **Anggota dan peran**, lalu pilih **Kuota cuti tahunan…** dari menu seorang anggota.
   Sisa cuti orang itu mengikuti angka yang baru.

### Absensi

Hanya ada di ruang kerja pada server.

1. Klik **Absensi** di sidebar, lalu **Masuk**.
   Waktunya dicatat oleh server.
2. Coba **Istirahat**, **Lanjut bekerja**, **Kerja di luar**, dan **Pulang**.
   Lama bekerja dan lama istirahat dihitung terpisah.
3. Buka halaman yang sama sebagai pemilik atau admin.
   **Hari ini** menampilkan semua orang kecuali tamu. Riwayat orang lain tidak tampil.
4. Di bagian bulan, klik **Salin rekap**, lalu tempel di spreadsheet.
   Setiap hari menjadi satu baris, dengan total di bawahnya. Tombol panah membuka bulan sebelumnya.

### Sales

Hanya ada di ruang kerja pada server.

1. Sebagai pemilik atau admin, klik **Sales** di sidebar, lalu **Deal baru**.
   Isi klien, pekerjaan, dan nilainya. Kontak, tanggal target, dan proyek boleh kosong. Lalu simpan.
   Nama kontak yang belum dikenal otomatis masuk ke tab **Kontak**.
2. Ubah tahapnya dari baris deal menjadi **Menang**.
   Nilai per tahap, pipeline terbuka, dan win rate ikut berubah.
3. Buka menu di ujung baris, lalu pilih **Hapus**.
   Deal hilang, dan **Urungkan** mengembalikannya.
4. Ketik nama klien, kontak, atau proyek di kolom pencarian.
   Hanya deal yang cocok yang tampil. **Buka proyek** di menu baris membuka proyeknya.
5. Ubah **Terbaru** di samping pencarian menjadi **Target terdekat**.
   Deal terbuka dengan tanggal terdekat tampil di atas. Tanggal yang sudah lewat berwarna merah.
6. Buka tab **Kontak**, lalu ubah satu kontak lewat menu di ujung baris.
   Isi jabatan, telepon, atau email. Menu yang sama menyalin telepon dan email.
7. Buat deal lagi untuk klien yang sama.
   Kontak klien itu langsung ditawarkan di bawah kolom kontak.
8. Klik **Atur akses**, pilih satu anggota, lalu simpan.
   Menu Sales langsung muncul di aplikasi anggota itu, dan hilang lagi saat aksesnya dicabut.

## Inbox dan notifikasi

1. Klik **Inbox** di sisi kiri.
   Sebutan, tugas, persetujuan, dan reaksi terkumpul di satu daftar.
2. Tekan panah bawah, lalu Enter.
   Percakapan aslinya terbuka di panel kanan, dan kabar itu menjadi sudah dibaca.
3. Kembali ke daftar dengan Escape, lalu tekan E.
   Kabar itu selesai dan hilang dari daftar. Cmd+Z mengembalikannya.
4. Tekan H pada kabar lain dan pilih **1 jam lagi**.
   Kabar itu pindah ke tab **Ditunda**.
5. Tekan Cmd+Shift+M.
   **Jangan ganggu** menyala selama satu jam. Tekan sekali lagi untuk mematikan.
6. Tekan Cmd+, lalu pilih **Notifikasi**.
   Atur kabar untuk setiap obrolan, **Kata kunci**, dan **Jadwal mingguan** di sini.
7. Tutup jendela utama dengan tombol merah, atau tombol silang di Windows dan Linux.
   Aplikasi tetap berjalan: kabar masuk sebagai notifikasi sistem, dan angka muncul di ikon Dock.
   Klik ikonnya untuk kembali.
8. Klik foto Anda di kiri bawah, lalu **Keluar dari inupm**.
   Aplikasi berhenti, dan tidak ada kabar sampai dibuka lagi.

## Panggilan dan rapat

Mikrofon dan kamera Anda tidak dipakai. Semua orang di panggilan hanyalah contoh.

1. Di **peluncuran-q1**, klik **Ikut · 3**.
   Halaman panggilan terbuka bersama Yohanes, Farhan, dan Clara.
2. Tekan M, V, dan H.
   Mikrofon dibisukan, kamera menyala, dan tangan Anda terangkat di layar.
3. Klik kanal lain.
   Panggilan tetap berjalan dalam bilah kecil di atas.
4. Klik **Keluar**, atau tekan Cmd+Shift+E.
5. Buka pesan langsung **Rani Anggraini**. Klik ikon telepon, lalu **Panggil Rani**.
   Rani mengangkat dalam beberapa detik.
6. Akhiri panggilan, lalu tulis `Boleh telepon balik?`
   Rani menelepon Anda. Klik **Jawab** atau **Tolak**.
   Ulangi dari kanal lain dan biarkan berdering sekitar 25 detik. Di **Inbox** muncul "Panggilan tak terjawab", yang terbaca begitu percakapannya Anda buka.
7. Panggil **Tio Pranata**, yang sedang offline.
   Setelah sekitar 10 detik muncul keterangan bahwa panggilan tidak dijawab.
8. Di **desain**, klik ikon telepon, lalu **Rencanakan rapat…** Isi judul dan klik **Rencanakan**.
   Kabar rapat muncul di obrolan.

## Kantor virtual

1. Klik **Kantor** di kanan atas, atau tekan Cmd+Shift+O.
2. Klik dua kali di dalam ruang **Rinjani**.
   Karakter Anda berjalan ke sana. Panggilan terbuka, karena ruang itu terhubung ke **#operasional**.
3. Klik **Ke meja saya**.
   Anda kembali dan panggilan ditinggalkan.
4. Klik **Daftar**.
   Semua ruang dan orang tampil sebagai daftar.
5. Klik **Ketuk** pada **Merapi**, yang sedang dipakai tiga orang.
   Setelah beberapa detik tombolnya menjadi **Masuk**.
6. Klik **Datangi** pada Rani Anggraini, lalu buka **Denah**.
   Karakter Anda berdiri di dekat mejanya.
7. Tekan M untuk menampilkan atau menyembunyikan peta kecil. Perbesar dan perkecil dengan Cmd+= dan Cmd+-.

## Pencarian dan Cmd+K

1. Tekan Cmd+K dan ketik nama orang, kanal, tugas, atau perintah. Tekan Enter untuk membuka.
   Coba `Rani`, `PG-209`, atau `Otomatisasi`.
2. Tekan Cmd+Shift+F, lalu ketik `gudang`.
   Hasilnya terbagi menjadi **Pesan**, **File**, **Dokumen**, **Komentar**, dan **Target**.
3. Persempit hasil dengan pilihan orang, tempat, waktu, dan isi di bawah kolom pencarian.
4. Buka **peluncuran-q1**, tekan Cmd+F, lalu ketik `gudang`.
   Pencarian ini hanya untuk obrolan yang terbuka. Tombol **Cari juga di utas** memperluasnya.

## Perintah garis miring dan otomatisasi

### Perintah

1. Di **desain**, ketik `/`.
   Daftar perintah muncul.
2. Ketik `/tugas Cek stok pita label` lalu Enter.
   Formulir tugas terbuka dengan judul itu.
3. Ketik `/status Rapat vendor` lalu Enter.
   Status Anda berubah. Muncul kabar dengan **Urungkan**.
4. Ketik `/apaini` lalu Enter.
   Aplikasi memberi tahu bahwa perintah itu tidak ada dan tidak langsung mengirimnya.

Perintah lain: `/ingatkan`, `/persetujuan`, `/rapat`, `/panggil`, `/bisukan`, `/undang`, dan `/kirimnanti`.

### Otomatisasi

1. Di **operasional**, kirim `Forklift nomor 2 rusak lagi.`
   Aturan **Laporan kerusakan jadi tugas** membuat tugas "Periksa: Forklift nomor 2 rusak lagi." untuk Agus Wijaya.
2. Klik nama ruang kerja **Arunika Logistik**, lalu **Otomatisasi**.
   Semua aturan ada di sini, lengkap dengan kapan terakhir berjalan.
3. Di bawah **Mulai dari contoh**, klik **Kabar saat tugas terblokir**.
4. Klik **Coba dulu**.
   Aplikasi menunjukkan yang akan terjadi tanpa mengubah apa pun.
5. Klik **Buat aturan**. Lalu ubah status tugas PG-216 menjadi **Terblokir**.
   Aturan mengirim pesan ke **#peluncuran-q1**.
6. Buat aturan lain dengan pemicu **tugas baru dibuat**, lalu buat tugas di proyeknya.
   Aturan langsung berjalan untuk tugas itu.

### Aplikasi

1. Klik nama ruang kerja, lalu **Aplikasi**.
2. Pada **Mesin cetak kemasan**, klik **Kirim contoh**, lalu **Kirim**.
   Pesan contoh masuk ke **desain**.

## Akun, peran, dan ruang kerja

1. Klik **Arunika Logistik** di kiri atas, lalu **Anggota dan peran**.
   Halaman ini punya tab **Anggota**, **Undangan**, **Peran**, dan **Riwayat pengelolaan**.
2. Klik **Undang orang**, tulis `coba@contoh.example`, lalu klik **Undang**.
   Undangan tercatat di **Undangan** dan **Riwayat pengelolaan**, tetapi email tidak dikirim.
3. Dari menu yang sama, pilih **Koperasi Sinar Tani**.
   Di sini Anda **Tamu**, jadi menu dan isinya lebih sedikit. Kembali lewat menu yang sama.
4. Klik **Buat ruang kerja…** kalau ingin mulai dari ruang kerja kosong.
5. Klik **Keluar dari akun**.
   Layar **Masuk ke inupm** muncul dengan email yang sudah terisi.

### Perangkat dan server tertutup

Bagian ini hanya ada di ruang kerja server.

1. Masuk dengan akun yang sama di dua komputer.
2. Di komputer pertama, buka **Pengaturan** > **Perangkat**. Keduanya ada di daftar, dan komputer yang sedang dipakai bertanda **Perangkat ini**.
3. Klik **Keluarkan** pada komputer kedua, lalu setujui. Dalam beberapa saat komputer kedua diminta masuk lagi. Pesan yang sudah tersimpan di sana masih bisa dibaca.
4. Kalau pengelola server memasang `INUPM_NEW_WORKSPACES=owners`, masuk dengan alamat baru yang tidak diundang. Pilihan **Buat ruang kerja baru** tidak ada, tetapi tautan undangan tetap bisa dipakai.

### Mendaftar dan masuk

Mendaftar dan masuk memakai alur yang sama, tanpa kata sandi: email dan kode enam angka, atau akun Google, lalu langkah yang sesuai dengan alamatnya. Di bawah kartu ada satu alamat contoh untuk setiap cara. Mulailah setiap percobaan dari layar masuk, lewat **Keluar dari akun**.

**Alamat yang sudah terdaftar**

1. Klik `bima.saputra@arunika.example`, lalu ketik `123456`.
2. Pilih ruang kerja dengan panah dan Enter, atau klik.
   Ruang kerja yang terakhir dibuka ada di urutan pertama.

**Alamat yang diundang**

1. Klik alamat bertanda **diundang**, lalu ketik `123456`. Kalau Anda tadi mengundang `coba@contoh.example`, alamat itulah yang muncul.
2. Isi nama. **Acak** mengganti karakter, dan **Tambah foto…** bersifat opsional. **Pilihan lain** membuka pilihan untuk menolak undangan atau membuat ruang kerja sendiri.
3. Klik **Gabung**.
   Anda masuk ke ruang kerja dengan nama dan orang yang sama, tetapi hanya ada satu kanal kosong. Tanpa server, akun belum berbagi data.
4. Keluar, lalu masuk lagi sebagai Bima. Di **Anggota dan peran**, orang baru itu ada di **Anggota**, dan **Riwayat pengelolaan** mencatat bahwa ia bergabung.

**Alamat baru**

1. Klik `baru@contoh.example`, atau tulis alamat lain, lalu ketik `123456`.
2. Isi nama, lalu ikuti tiga langkah untuk membuat ruang kerja.
   Anda menjadi **Pemilik**, dan data Bima tidak terlihat dari akun ini.

**Dengan Google**

1. Klik **Lanjutkan dengan Google**.
   Kartu berganti menjadi **Lanjutkan di browser**. Ini demo, jadi browser tidak dibuka dan Google tidak dihubungi.
2. Di bawah kartu, pilih jawaban Google: salah satu dari tiga alamat contoh.
   Langkah berikutnya sama seperti dengan kode, dan alamat yang sama membuka akun yang sama. Untuk orang baru, nama dari Google sudah terisi dan terpilih, jadi bisa langsung diganti dengan mengetik.
3. Ulangi, lalu pilih **Dibatalkan di browser**.
   Anda kembali ke kolom email dengan penjelasan di bawah tombol Google.
4. Tulis sebuah alamat, klik **Lanjutkan dengan Google**, lalu klik **Batal** atau tekan Escape.
   Alamat yang Anda tulis masih ada.

**Kode dan kesalahan**

| Yang dicoba | Hasil |
| --- | --- |
| `000000` | Kode salah. Setelah lima kali, kode tidak berlaku lagi |
| `111111` | Kode sudah kedaluwarsa |
| Enam angka lain | Kode benar |
| Salin kode, lalu Cmd+V | Kode terisi dan langsung diperiksa |
| **Kirim ulang kode** | Bisa dipakai setelah 30 detik |
| Escape | Mundur satu langkah. Yang sudah ditulis tetap ada |

Untuk mencoba tanpa koneksi, pilih **Terputus** di **Pengaturan** > **Sistem** > **Simulasi koneksi**, lalu keluar dari akun. Kode tidak bisa dikirim, Google tidak bisa dihubungi, dan catatan di bawah kartu punya tombol **Sambungkan lagi**.

## Pengaturan dan tampilan

1. Tekan Cmd+, untuk membuka **Pengaturan**.
2. Di **Profil**, ubah nama atau karakter Anda. **Acak** memilih rupa secara acak.
   Karakter di kantor ikut berubah.
3. Masih di **Profil**, klik **Ganti foto…** dan pilih gambar PNG, JPEG, atau WebP. Anda juga bisa menjatuhkan gambar di atas foto.
   Geser foto dan atur **Ukuran**, lalu klik **Pakai foto**. Dengan keyboard, pakai tombol panah, + dan -, lalu Enter. Foto tampil di pesan, tugas, dan daftar orang. Di kantor tetap karakter Anda.
4. Klik **Hapus foto**, lalu **Urungkan**.
   Foto yang sama kembali.
5. Pilih file lain, misalnya GIF.
   Aplikasi menjelaskan kenapa file itu tidak bisa dipakai, dan foto Anda tidak berubah.
6. Di **Status**, klik **Fokus**, lalu **Pasang status**.
7. Di **Tampilan**, coba **Terang**, **Gelap**, dan warna seperti **Laguna** atau **Senja**. Ukuran teks juga ada di sini.
   Perubahan langsung terlihat.
8. Di **Sistem**, ganti bahasa ke **English**, lalu kembali ke **Bahasa Indonesia**.
9. Masih di **Sistem**, pilih **Terputus** pada **Simulasi koneksi**, lalu kirim sebuah pesan.
   Pesan **Menunggu koneksi**. Pilih **Terhubung** supaya pesan terkirim.
10. Mulai sebuah panggilan, lalu pilih **Terputus** lagi.
    Panggilan berakhir dengan pemberitahuan. Pilih **Terhubung** setelah itu, karena panggilan butuh koneksi.
11. **Jawaban rekan** di **Sistem** mengatur apakah rekan contoh membalas Anda.
12. Nyalakan **Buka saat komputer menyala** di **Sistem**, lalu keluar dari komputer dan masuk lagi.
    inupm terbuka tanpa muncul di depan. Klik ikonnya untuk membuka jendela. Di macOS, pindahkan dulu inupm ke folder Aplikasi.
13. Jalankan inupm sekali lagi saat masih terbuka.
    Jendela yang sudah ada maju ke depan, dan tidak ada jendela kedua. Di Linux dengan Wayland, desktop kadang hanya menandai ikonnya.
14. Di versi yang dirilis lewat GitHub, buka **Sistem** > **Tentang**, lalu klik **Periksa sekarang**.
    Kalau ada versi baru, inupm mengunduhnya dan menawarkan **Mulai ulang**. Tanpa itu, versi baru dipasang saat aplikasi ditutup.
15. **Pintasan** memuat semua pintasan.

## Penyimpanan dan membuka ulang

Tidak ada tombol simpan. Perubahan disimpan sekitar satu detik setelah terjadi, dan sekali lagi saat Anda keluar.

1. Kirim sebuah pesan, lalu buka **Portal gudang** dalam bentuk **Papan**.
2. Tekan Cmd+Q, lalu jalankan aplikasi lagi dengan perintah yang sama.
   Papan terbuka lagi, dan pesan Anda masih ada.
3. Di papan itu, pasang sebuah filter. Buka kanal **operasional**, lalu gulir ke pesan lama. Klik kanan **desain** dan pilih **Buka di jendela baru**.
4. Tekan Cmd+Q, lalu jalankan lagi.
   Obrolan terbuka di pesan yang sama. Jendela kedua ada di tempatnya, di belakang jendela utama. Filter papan masih terpasang.
5. Tutup jendela kedua, tekan Cmd+Q, lalu jalankan lagi.
   Jendela itu tidak muncul lagi, karena Anda menutupnya sendiri.
6. Di **Pengaturan** > **Sistem** > **Data**, klik **Ekspor…** untuk membuat satu berkas cadangan. **Impor…** mengganti semua isi dengan berkas itu.

Pakai satu aplikasi saja untuk satu folder data. Kalau dijalankan lagi, jendela yang sudah terbuka maju ke depan.

Panel kanan yang masih terbuka kembali dengan isi dan posisi gulir yang sama. Jendela panggilan, panel ruangan di kantor, dan riwayat Cmd+Z tidak kembali setelah aplikasi dibuka ulang.

## Pintasan yang paling berguna

Pintasan satu huruf bekerja saat kursor tidak berada di kolom teks. Klik dulu baris, kartu, atau pesannya.

| Tempat | Tombol | Hasil |
| --- | --- | --- |
| Di mana saja | Cmd+K | Cari atau buka apa pun |
| Di mana saja | Cmd+Shift+F | Cari di semua pesan, file, dan dokumen |
| Di mana saja | Cmd+N | Obrolan baru |
| Di mana saja | Cmd+, | Pengaturan |
| Di mana saja | Cmd+Shift+O | Pindah antara Kerja dan Kantor |
| Di mana saja | Cmd+Shift+M | Jangan ganggu selama 1 jam, atau matikan |
| Di mana saja | Cmd+[ dan Cmd+] | Kembali dan maju |
| Di mana saja | Option+Atas dan Option+Bawah | Obrolan sebelumnya dan berikutnya |
| Di mana saja | Cmd+\ | Tampilkan atau sembunyikan sidebar |
| Obrolan | Cmd+F | Cari di obrolan ini |
| Obrolan | Cmd+1 sampai Cmd+4 | Pesan, File, Dokumen, Tugas |
| Kolom pesan | Panah atas saat kosong | Ubah pesan terakhir Anda |
| Pesan | T, K, E | Balas di utas, jadikan tugas, ubah |
| Proyek | C | Tugas baru |
| Tugas | S, A, P, D | Status, pemegang, prioritas, tenggat |
| Inbox | E, U, H | Selesai, tandai dibaca, ingatkan nanti |
| Persetujuan | A, D | Setujui, tolak |
| Panggilan | Cmd+Shift+Y, Cmd+Shift+E | Bisukan mikrofon, keluar |
| Kantor | WASD atau panah | Berjalan |
| Kantor | E, K, H | Sapa, ketuk, ke meja saya |
| Kantor | M, L | Peta kecil, denah atau daftar |

## Yang masih simulasi dan batasnya

Tahap ini menguji tampilan dan alur kerja. Belum ada server.

- **Rekan:** menjawab sendiri dengan kalimat yang sudah disiapkan. Mereka tidak memahami isi pesan Anda.
- **Siapa yang menjawab:** pesan biasa di kanal hanya mendapat reaksi. Pertanyaan, sebutan, dan pesan langsung mendapat jawaban. Dewi Kartika (Jangan ganggu) dan Tio Pranata (offline) tidak menjawab.
- **Panggilan:** tanpa suara, gambar, atau layar sungguhan.
- **Aplikasi:** Google Calendar, Google Drive, GitHub, dan webhook belum tersambung di ruang kerja contoh. Di ruang kerja pada server, GitHub bisa disambungkan sungguhan.
- **Undangan:** tidak mengirim email.
- **Masuk akun:** hanya demo dan tidak melindungi data. Kode tidak dikirim, tombol Google tidak menghubungi Google, dan akun belum berbagi data karena belum ada server. Siapa pun yang memakai Mac Anda bisa membukanya.
- **Satu komputer:** data tidak tersinkron ke perangkat atau orang lain.
- **File biasa:** hanya lokasinya yang dicatat. Kalau file dipindahkan, inupm tidak menemukannya lagi. Gambar yang ditempel ikut disimpan.
- **Jam contoh:** dimulai Jumat, 8 Januari 2027 pukul 10.24, lalu maju mengikuti waktu sungguhan, juga saat aplikasi ditutup. Setelah beberapa hari, tugas contoh menjadi terlambat dan "hari ini" bergeser. Kembalikan data contoh kalau ingin keadaan yang sama dengan panduan ini.

## Melaporkan masalah

Kirim satu catatan untuk setiap masalah. Tidak perlu istilah teknis. Yang membantu:

1. **Tempat:** halaman, kanal, atau tugas yang terbuka, misalnya "Papan di Portal gudang".
2. **Langkah:** apa saja yang Anda klik atau ketik, berurutan dari awal.
3. **Harapan dan kenyataan:** apa yang Anda kira terjadi, dan apa yang terjadi.
4. **Berulang atau tidak:** apakah muncul lagi saat langkahnya diulang.
5. **Tangkapan layar:** tekan Cmd+Shift+4, lalu Spasi, lalu klik jendela inupm.
6. **Keadaan:** tema, bahasa, ukuran jendela, dan apakah Anda memakai `INUPM_DATA`.

Kalau aplikasi tertutup sendiri, salin juga beberapa baris terakhir di Terminal. Kalau data terlihat rusak, jangan kembalikan data contoh dulu. Tutup aplikasi dan salin folder datanya, karena isinya membantu mencari penyebab.

Kesan juga berguna, misalnya kata yang membingungkan, tombol yang sulit ditemukan, atau bagian yang terasa lambat.
