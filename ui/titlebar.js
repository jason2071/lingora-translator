(() => {
  const invoke = (cmd) => window.__TAURI__.core.invoke(cmd).catch(() => {});
  const bind = (id, cmd) => {
    const el = document.getElementById(id);
    if (el) el.addEventListener('click', () => invoke(cmd));
  };
  bind('winMin', 'window_minimize');
  bind('winMax', 'window_toggle_maximize');
  bind('winClose', 'window_close');
})();
