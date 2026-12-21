/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./scan.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  theme: {
    extend: {
      fontFamily: {
        sans: [
          'var(--font-portal)',
        ],
        system: [
          'system-ui',
          '-apple-system',
          'BlinkMacSystemFont',
          '"Segoe UI"',
          'Roboto',
          'Oxygen',
          'Ubuntu',
          'Cantarell',
          'sans-serif',
        ],
      },
      colors: {
        accent: {
          DEFAULT: 'var(--accent)',
          hover: 'var(--accent-hover)',
          soft: 'var(--accent-soft)',
          ink: 'var(--accent-ink)',
          text: 'var(--accent-text)',
          icon: 'var(--accent-icon)',
        },
        'app-bg': 'var(--app-bg)',
        'frame-bg': 'var(--frame-bg)',
        canvas: 'var(--frame-bg)',
        surface: 'var(--surface)',
        subtle: 'var(--bg-subtle)',
        line: 'var(--line)',
        ink: {
          DEFAULT: 'var(--ink)',
          secondary: 'var(--muted)',
          muted: 'var(--text-muted)',
        },
        muted: 'var(--muted)',
        good: {
          DEFAULT: 'var(--good)',
          soft: 'var(--good-soft)',
          text: 'var(--good-text)',
        },
        bad: {
          DEFAULT: 'var(--bad)',
          soft: 'var(--bad-soft)',
          text: 'var(--bad-text)',
        },
        cyan: {
          DEFAULT: 'var(--cyan)',
          soft: 'var(--cyan-soft)',
          ink: 'var(--cyan-ink)',
          text: 'var(--cyan-text)',
        },
        warn: {
          DEFAULT: 'var(--warn)',
          soft: 'var(--warn-soft)',
          text: 'var(--warn-text)',
        },
        brand: {
          blue: '#4688BD',
          'blue-hover': '#366E9B',
          'blue-soft': '#EAF2F8',
          navy: '#151B2D',
          gold: '#FFA500',
          'gold-hover': '#E69500',
          'gold-soft': '#FFF4E0',
          emerald: '#1F9D6B',
          'emerald-soft': '#E3F6EC',
          cyan: '#83D7EA',
          'cyan-soft': '#E6F7FB',
          indigo: '#4688BD',
        }
      },
      boxShadow: {
        xs: '0 1px 2px 0 rgba(21, 27, 45, 0.04)',
        card: '0 1px 3px 0 rgba(21, 27, 45, 0.04), 0 1px 2px -1px rgba(21, 27, 45, 0.02)',
        'card-hover': '0 8px 22px -6px rgba(21, 27, 45, 0.09)',
        frame: '0 20px 50px -20px rgba(21, 27, 45, 0.14)',
      },
    },
  },
  plugins: [],
}
