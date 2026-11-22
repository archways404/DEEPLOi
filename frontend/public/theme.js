(() => {
  const theme = localStorage.getItem('deplj-theme') || 'dark'
  document.documentElement.classList.toggle('dark', theme === 'dark')
  document.documentElement.dataset.theme = theme
})()
