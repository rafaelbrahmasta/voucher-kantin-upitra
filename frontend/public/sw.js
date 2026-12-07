const CACHE_NAME = 'voucher-kantin-scan-v3'
const ASSETS_CACHE = 'voucher-kantin-assets-v3'
const ASSETS_PREFIX = '/assets/'
const SCAN_EXACT = '/scan'
const SCAN_HTML = '/scan.html'
const SCAN_PREFIX = '/scan/'
const API_PREFIX = '/api/'

// Versi nama cache. Saat aktivasi, cache lama yang tidak cocok dengan versi
// ini dihapus sehingga aset versi deployment lama tidak tersisa dan browser
// tidak memuat bundel JS/CSS yang usang.

self.addEventListener('install', (event) => {
  // skipWaiting memaksa service worker baru mengaktifkan dirinya segera tanpa
  // menunggu semua tab lama ditutup. Penting untuk /scan agar pembaruan
  // deployment segera diterima pelanggan kasir tanpa memuat ulang tab secara manual.
  self.skipWaiting()
})

self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys()
      await Promise.all(
        keys
          .filter((key) => key !== CACHE_NAME && key !== ASSETS_CACHE)
          .map((key) => caches.delete(key))
      )
      // clients.claim memungkinkan service worker mengontrol halaman yang sudah
      // terbuka saat aktifasi, tanpa perlu muat ulang halaman. Digunakan dengan
      // hati-hati hanya pada /scan karena halaman ini ringan dan aman diambil
      // alih oleh SW baru; admin/finance tidak mendaftarkan SW sama sekali.
      await clients.claim()
    })()
  )
})

function isApi(url) {
  return url.pathname.startsWith(API_PREFIX)
}

function isAssets(url) {
  return url.origin === self.location.origin && url.pathname.startsWith(ASSETS_PREFIX)
}

function isScanNavigation(request) {
  if (request.mode !== 'navigate') return false
  const url = new URL(request.url)
  return (
    url.origin === self.location.origin &&
    (url.pathname === SCAN_EXACT ||
      url.pathname === SCAN_HTML ||
      url.pathname.startsWith(SCAN_PREFIX))
  )
}

async function cacheFirst(request) {
  const cached = await caches.match(request)
  if (cached) return cached
  try {
    const response = await fetch(request)
    if (response.ok) {
      const cache = await caches.open(ASSETS_CACHE)
      cache.put(request, response.clone())
    }
    return response
  } catch {
    return cached || new Response('', { status: 504, statusText: 'Gateway Timeout' })
  }
}

// Navigasi ke /scan: network-first dengan batas waktu 3 detik. Jika jaringan
// tidak merespons dalam 3 detik atau gagal, gunakan salinan cache jika ada;
// halaman offline sebagai terakhir. Cache hanya menyimpan respons GET
// same-origin dengan status ok, sehingga /api/* dan /auth/* tidak pernah masuk.
//
// Chunk lama setelah deploy baru: aset Vite dinamai berhash, sehingga index.html
// versi baru merujuk chunk baru dan chunk versi deployment lama tak lagi dirujuk.
// Saat SW baru teraktivasi, seluruh cache versi lama dihapus (di activate di atas),
// jadi chunk usang tidak akan pernah kembali terpakai. Halaman yang masih dikendalikan
// SW lama tetap menggunakan chunk lama sampai tab dimuat ulang, lalu index.html
// (Cache-Control: no-cache) diambil ulang dan SW baru mengkliem semua halaman aktif.
async function networkFirstScan(request) {
  const timeoutMs = 3000
  const timeout = new Promise((_, reject) => {
    setTimeout(
      () => reject(new Error('jaringan tidak merespons dalam 3 detik')),
      timeoutMs
    )
  })
  try {
    const response = await Promise.race([fetch(request), timeout])
    if (response.ok && request.method === 'GET') {
      const cache = await caches.open(CACHE_NAME)
      cache.put(request, response.clone())
    }
    return response
  } catch {
    const cached = await caches.match(request)
    if (cached) return cached
    return new Response(
      '<!doctype html><html><body class="bg-canvas text-ink font-sans p-4"><h2>Anda sedang offline</h2><p>Tidak dapat memuat halaman scanner. Periksa koneksi internet dan coba lagi.</p><button onclick="location.reload()">Muat Ulang</button></body></html>',
      { status: 503, headers: { 'Content-Type': 'text/html; charset=utf-8' } }
    )
  }
}

self.addEventListener('fetch', (event) => {
  // Hanya tangani metode GET; permintaan lain (POST/PUT/dst.) dibiarkan ke jaringan.
  if (event.request.method !== 'GET') return

  const url = new URL(event.request.url)

  // /api/* dan /auth/* TIDAK PERNAH di-cache dan selalu langsung ke jaringan.
  // Data voucher, sesi, dan respons API apa pun tidak disimpan oleh service worker.
  if (isApi(url) || url.pathname.startsWith('/auth/')) {
    return
  }

  // Aset berhash di /assets/*: cache-first (cepat, hemat bandwidth).
  if (isAssets(url)) {
    event.respondWith(cacheFirst(event.request))
    return
  }

  // Navigasi ke /scan: network-first, fallback ke cache saat offline.
  if (isScanNavigation(event.request)) {
    event.respondWith(networkFirstScan(event.request))
    return
  }

  // Seluruhnya: biarkan jaringan menangani (tidak ada respons palsu dari SW).
})
