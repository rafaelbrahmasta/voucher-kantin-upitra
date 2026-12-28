-- 0015: Bersihkan nama & unit "Demo" pada data staf/peserta agar tampil realistis di UI riwayat.
-- Catatan: skema proyek menyimpan nama & unit peserta pada tabel `staff` (kolom `name`, `unit`).

UPDATE staff
SET name = CASE
    WHEN name = 'Peserta Riwayat Demo 1'  THEN 'Ahmad Rizki'
    WHEN name = 'Peserta Riwayat Demo 2'  THEN 'Siti Nurhaliza'
    WHEN name = 'Peserta Riwayat Demo 3'  THEN 'Bambang Wijaya'
    WHEN name = 'Peserta Riwayat Demo 4'  THEN 'Dewi Lestari'
    WHEN name = 'Peserta Riwayat Demo 5'  THEN 'Eko Prasetyo'
    WHEN name = 'Peserta Riwayat Demo 6'  THEN 'Fitriani'
    WHEN name = 'Peserta Riwayat Demo 7'  THEN 'Gunawan Hidayat'
    WHEN name = 'Peserta Riwayat Demo 8'  THEN 'Hesti Purnama'
    WHEN name = 'Peserta Riwayat Demo 9'  THEN 'Irfan Maulana'
    WHEN name = 'Peserta Riwayat Demo 10' THEN 'Kartika Sari'
    ELSE name
  END,
  unit = CASE
    WHEN name = 'Peserta Riwayat Demo 1'  THEN 'Fakultas Teknik'
    WHEN name = 'Peserta Riwayat Demo 2'  THEN 'Fakultas Ekonomi'
    WHEN name = 'Peserta Riwayat Demo 3'  THEN 'Fakultas Hukum'
    WHEN name = 'Peserta Riwayat Demo 4'  THEN 'Fakultas Kedokteran'
    WHEN name = 'Peserta Riwayat Demo 5'  THEN 'Fakultas MIPA'
    WHEN name = 'Peserta Riwayat Demo 6'  THEN 'Fakultas Teknik'
    WHEN name = 'Peserta Riwayat Demo 7'  THEN 'Fakultas Ekonomi'
    WHEN name = 'Peserta Riwayat Demo 8'  THEN 'Fakultas Hukum'
    WHEN name = 'Peserta Riwayat Demo 9'  THEN 'Fakultas MIPA'
    WHEN name = 'Peserta Riwayat Demo 10' THEN 'Fakultas Kedokteran'
    WHEN unit = 'Unit Demo UPITRA'        THEN 'Fakultas Teknik'
    ELSE unit
  END
WHERE name LIKE 'Peserta Riwayat Demo %'
   OR unit = 'Unit Demo UPITRA';
