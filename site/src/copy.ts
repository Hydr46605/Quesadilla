export function enableCopy(container: Element) {
  const button = container.querySelector('button')!;
  const code = container.querySelector('code')!;
  const message = button.querySelector('span')!;
  const italian = () => document.documentElement.lang === 'it';
  const restore = () => {
    message.textContent = italian() ? 'Copia' : 'Copy';
  };
  let reset = 0;
  button.hidden = false;
  document.addEventListener('quesadilla:language', restore);
  button.addEventListener('click', async () => {
    clearTimeout(reset);
    try {
      await navigator.clipboard.writeText(code.textContent!);
      message.textContent = italian() ? 'Copiato' : 'Copied';
    } catch {
      window.getSelection()?.selectAllChildren(code);
      message.textContent = italian() ? 'Copia manualmente' : 'Copy manually';
    }
    reset = window.setTimeout(restore, 2500);
  });
}
