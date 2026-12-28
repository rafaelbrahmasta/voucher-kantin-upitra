import React, { useEffect, useMemo, useState } from 'react'
import { HistoryDayGroup } from '../types'

interface RevenueSummaryCardProps {
  days: HistoryDayGroup[]
  selectedMonth: string
  todayDateWib: string
}

type ViewMode = 'day' | 'week'

const DAY_SHORT_ID = ['Min', 'Sen', 'Sel', 'Rab', 'Kam', 'Jum', 'Sab'] as const
const MONTH_SHORT_ID = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'Mei',
  'Jun',
  'Jul',
  'Agu',
  'Sep',
  'Okt',
  'Nov',
  'Des',
] as const

function parseDateUtc(dateStr: string): Date {
  const [y, m, d] = dateStr.split('-').map(Number)
  return new Date(Date.UTC(y || 2026, (m || 1) - 1, d || 1, 12, 0, 0))
}

function formatDateKey(dt: Date): string {
  const y = dt.getUTCFullYear()
  const m = String(dt.getUTCMonth() + 1).padStart(2, '0')
  const d = String(dt.getUTCDate()).padStart(2, '0')
  return `${y}-${m}-${d}`
}

function addDays(dateStr: string, delta: number): string {
  const dt = parseDateUtc(dateStr)
  dt.setUTCDate(dt.getUTCDate() + delta)
  return formatDateKey(dt)
}

function getMondayOfWeek(dateStr: string): string {
  const dt = parseDateUtc(dateStr)
  const day = dt.getUTCDay() // 0=Min, 1=Sen, ..., 6=Sab
  const diff = day === 0 ? -6 : 1 - day
  dt.setUTCDate(dt.getUTCDate() + diff)
  return formatDateKey(dt)
}

function formatMonthDay(dateStr: string): { month: string; day: number; dayName: string } {
  const dt = parseDateUtc(dateStr)
  return {
    month: MONTH_SHORT_ID[dt.getUTCMonth()],
    day: dt.getUTCDate(),
    dayName: DAY_SHORT_ID[dt.getUTCDay()],
  }
}

function formatWeekLabel(weekStart: string): string {
  const weekEnd = addDays(weekStart, 6)
  const s = formatMonthDay(weekStart)
  const e = formatMonthDay(weekEnd)
  if (s.month === e.month) {
    return `${s.month} ${s.day}-${e.day}`
  }
  return `${s.month} ${s.day}-${e.month} ${e.day}`
}

function formatCompactRupiah(amount: number): string {
  if (amount <= 0) return '0'
  if (amount >= 1_000_000) {
    const val = amount / 1_000_000
    return `${Number.isInteger(val) ? val : val.toFixed(1)}jt`
  }
  if (amount >= 1_000) {
    const val = amount / 1_000
    return `${Number.isInteger(val) ? val : val.toFixed(1)}rb`
  }
  return String(amount)
}

function getAnchorDate(selectedMonth: string, todayDateWib: string): string {
  if (todayDateWib.startsWith(`${selectedMonth}-`)) {
    return todayDateWib
  }
  const [y, m] = selectedMonth.split('-').map(Number)
  if (!y || !m) return todayDateWib
  // Hari terakhir bulan terpilih
  const lastDay = new Date(Date.UTC(y, m, 0, 12, 0, 0))
  return formatDateKey(lastDay)
}

export function RevenueSummaryCard({
  days,
  selectedMonth,
  todayDateWib,
}: RevenueSummaryCardProps) {
  const anchorDate = useMemo(
    () => getAnchorDate(selectedMonth, todayDateWib),
    [selectedMonth, todayDateWib]
  )

  const [viewMode, setViewMode] = useState<ViewMode>('day')
  const [selectedDate, setSelectedDate] = useState<string>(anchorDate)
  const [selectedWeekStart, setSelectedWeekStart] = useState<string>(() =>
    getMondayOfWeek(anchorDate)
  )

  useEffect(() => {
    setSelectedDate(anchorDate)
    setSelectedWeekStart(getMondayOfWeek(anchorDate))
  }, [anchorDate])

  // Peta tanggal -> agregasi dari data log existing
  const dayMap = useMemo(() => {
    const map = new Map<string, HistoryDayGroup>()
    for (const d of days) {
      map.set(d.date, d)
    }
    return map
  }, [days])

  // 7 kotak tanggal terakhir (berakhir di anchorDate)
  const dayOptions = useMemo(() => {
    const out: string[] = []
    for (let i = 6; i >= 0; i--) {
      out.push(addDays(anchorDate, -i))
    }
    return out
  }, [anchorDate])

  // 4 kotak rentang minggu (berakhir di minggu anchorDate)
  const weekOptions = useMemo(() => {
    const thisMonday = getMondayOfWeek(anchorDate)
    const out: string[] = []
    for (let i = 3; i >= 0; i--) {
      out.push(addDays(thisMonday, -i * 7))
    }
    return out
  }, [anchorDate])

  // 7 hari yang ditampilkan pada grafik batang
  const chartDates = useMemo(() => {
    if (viewMode === 'day') {
      return dayOptions
    }
    const out: string[] = []
    for (let i = 0; i < 7; i++) {
      out.push(addDays(selectedWeekStart, i))
    }
    return out
  }, [viewMode, dayOptions, selectedWeekStart])

  const chartData = useMemo(() => {
    return chartDates.map((date) => {
      const grp = dayMap.get(date)
      const meta = formatMonthDay(date)
      return {
        date,
        dayLabel: meta.dayName,
        dayNum: meta.day,
        count: grp?.count ?? 0,
        total: grp?.total ?? 0,
        voidCount: grp?.void_count ?? 0,
      }
    })
  }, [chartDates, dayMap])

  const maxNominal = useMemo(() => {
    const m = Math.max(...chartData.map((d) => d.total), 0)
    return m > 0 ? m : 1
  }, [chartData])

  // Agregasi angka besar + rincian
  const selectedDayData = dayMap.get(selectedDate)
  const summary = useMemo(() => {
    if (viewMode === 'day') {
      return {
        total: selectedDayData?.total ?? 0,
        count: selectedDayData?.count ?? 0,
        voidCount: selectedDayData?.void_count ?? 0,
      }
    }
    return chartData.reduce(
      (acc, d) => ({
        total: acc.total + d.total,
        count: acc.count + d.count,
        voidCount: acc.voidCount + d.voidCount,
      }),
      { total: 0, count: 0, voidCount: 0 }
    )
  }, [viewMode, selectedDayData, chartData])

  return (
    <div className="bg-white border border-gray-200 rounded-xl shadow-sm p-4 space-y-4">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-xs font-bold text-gray-900">Rangkuman Pendapatan</h3>
        <span className="text-[11px] font-medium text-gray-400">WIB</span>
      </div>

      {/* A. Tab Hari / Minggu */}
      <div className="flex border-b border-gray-200" role="tablist" aria-label="Mode ringkasan pendapatan">
        <button
          type="button"
          role="tab"
          aria-selected={viewMode === 'day'}
          onClick={() => setViewMode('day')}
          className={`flex-1 pb-2.5 text-xs font-bold transition-colors cursor-pointer border-b-2 ${
            viewMode === 'day'
              ? 'text-blue-600 border-blue-600'
              : 'text-gray-500 border-transparent hover:text-blue-600'
          }`}
        >
          Hari
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={viewMode === 'week'}
          onClick={() => setViewMode('week')}
          className={`flex-1 pb-2.5 text-xs font-bold transition-colors cursor-pointer border-b-2 ${
            viewMode === 'week'
              ? 'text-blue-600 border-blue-600'
              : 'text-gray-500 border-transparent hover:text-blue-600'
          }`}
        >
          Minggu
        </button>
      </div>

      {/* B. Selector Tanggal Horizontal */}
      {viewMode === 'day' ? (
        <div className="flex gap-2 overflow-x-auto pb-1 -mx-1 px-1">
          {dayOptions.map((date) => {
            const meta = formatMonthDay(date)
            const active = date === selectedDate
            return (
              <button
                key={date}
                type="button"
                onClick={() => setSelectedDate(date)}
                className={`shrink-0 min-w-[60px] px-2.5 py-2 rounded-xl border text-center transition-colors cursor-pointer ${
                  active
                    ? 'bg-blue-600 border-blue-600 text-white shadow-sm'
                    : 'bg-white border-gray-200 text-gray-700 hover:bg-blue-50 hover:border-blue-300'
                }`}
              >
                <div
                  className={`text-[10px] font-semibold uppercase ${
                    active ? 'text-blue-100' : 'text-gray-400'
                  }`}
                >
                  {meta.month}
                </div>
                <div className="text-sm font-extrabold tabular-nums leading-tight mt-0.5">
                  {meta.day}
                </div>
                <div
                  className={`text-[10px] font-medium mt-0.5 ${
                    active ? 'text-blue-100' : 'text-gray-500'
                  }`}
                >
                  {meta.dayName}
                </div>
              </button>
            )
          })}
        </div>
      ) : (
        <div className="flex gap-2 overflow-x-auto pb-1 -mx-1 px-1">
          {weekOptions.map((weekStart) => {
            const active = weekStart === selectedWeekStart
            return (
              <button
                key={weekStart}
                type="button"
                onClick={() => setSelectedWeekStart(weekStart)}
                className={`shrink-0 px-3 py-2 rounded-xl border text-xs font-bold whitespace-nowrap transition-colors cursor-pointer ${
                  active
                    ? 'bg-blue-600 border-blue-600 text-white shadow-sm'
                    : 'bg-white border-gray-200 text-gray-700 hover:bg-blue-50 hover:border-blue-300'
                }`}
              >
                {formatWeekLabel(weekStart)}
              </button>
            )
          })}
        </div>
      )}

      {/* C. Total Pendapatan Besar */}
      <div className="text-center py-2">
        <div className="text-[11px] font-medium text-gray-500">
          Total Pendapatan yang Diterima
        </div>
        <div className="text-3xl font-extrabold text-gray-900 font-mono tabular-nums tracking-tight mt-1">
          Rp{summary.total.toLocaleString('id-ID')}
        </div>
        <div className="text-xs font-semibold text-blue-600 mt-1 tabular-nums">
          {summary.count} transaksi
        </div>
      </div>

      {/* D. Grafik Batang per Hari (CSS murni) */}
      <div className="pt-2">
        <div className="h-32 flex items-end justify-between gap-1.5 border-b border-gray-200 pb-1 px-0.5">
          {chartData.map((bar) => {
            const pct = bar.total > 0 ? Math.max((bar.total / maxNominal) * 100, 6) : 0
            const isHighlighted =
              viewMode === 'day'
                ? bar.date === selectedDate
                : bar.date === todayDateWib
            return (
              <button
                key={bar.date}
                type="button"
                onClick={() => {
                  if (viewMode === 'day') setSelectedDate(bar.date)
                }}
                title={`${bar.dayLabel} ${bar.dayNum}: Rp${bar.total.toLocaleString('id-ID')} (${bar.count} transaksi)`}
                className={`flex-1 h-full flex flex-col items-center justify-end gap-1 ${
                  viewMode === 'day' ? 'cursor-pointer' : 'cursor-default'
                }`}
              >
                <span
                  className={`text-[9px] font-semibold tabular-nums leading-none whitespace-nowrap ${
                    isHighlighted ? 'text-blue-700' : 'text-gray-500'
                  }`}
                >
                  {formatCompactRupiah(bar.total)}
                </span>
                <div className="w-full flex-1 flex items-end justify-center">
                  {bar.total > 0 ? (
                    <div
                      style={{ height: `${pct}%` }}
                      className={`w-full max-w-[26px] rounded-t-md transition-all ${
                        isHighlighted ? 'bg-blue-600' : 'bg-blue-500 hover:bg-blue-600'
                      }`}
                    />
                  ) : (
                    <div
                      className={`w-full max-w-[26px] h-[2px] rounded-full ${
                        isHighlighted ? 'bg-blue-400' : 'bg-gray-200'
                      }`}
                    />
                  )}
                </div>
              </button>
            )
          })}
        </div>
        <div className="flex items-center justify-between gap-1.5 pt-1.5 px-0.5">
          {chartData.map((bar) => {
            const isHighlighted =
              viewMode === 'day'
                ? bar.date === selectedDate
                : bar.date === todayDateWib
            return (
              <div
                key={bar.date}
                className={`flex-1 text-center text-[10px] leading-tight ${
                  isHighlighted ? 'font-extrabold text-blue-600' : 'font-medium text-gray-500'
                }`}
              >
                <div>{bar.dayLabel}</div>
                <div className="text-[9px] opacity-80 tabular-nums">{bar.dayNum}</div>
              </div>
            )
          })}
        </div>
      </div>

      {/* E. Rincian (mode HARI) */}
      {viewMode === 'day' && (
        <div className="grid grid-cols-3 gap-2 pt-3 border-t border-gray-100">
          <div className="rounded-xl bg-blue-50/70 border border-blue-100 px-2.5 py-2 text-center">
            <div className="text-base font-extrabold text-blue-600 tabular-nums">
              {summary.count}
            </div>
            <div className="text-[10px] font-medium text-gray-600 mt-0.5">
              Jumlah Scan
            </div>
          </div>
          <div className="rounded-xl bg-blue-50/70 border border-blue-100 px-2.5 py-2 text-center">
            <div className="text-xs sm:text-sm font-extrabold text-blue-700 font-mono tabular-nums leading-6 truncate">
              Rp{summary.total.toLocaleString('id-ID')}
            </div>
            <div className="text-[10px] font-medium text-gray-600 mt-0.5">
              Total Nominal
            </div>
          </div>
          <div className="rounded-xl bg-gray-50 border border-gray-200 px-2.5 py-2 text-center">
            <div className="text-base font-extrabold text-rose-600 tabular-nums">
              {summary.voidCount}
            </div>
            <div className="text-[10px] font-medium text-gray-600 mt-0.5">
              Dibatalkan
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
