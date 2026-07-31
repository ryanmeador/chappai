const token = document.querySelector('meta[name="chappai-token"]').content;
const registry = document.querySelector('#registry');
const template = document.querySelector('#service-template');
const notice = document.querySelector('#notice');

async function load() {
  try {
    const response = await fetch('/api/status');
    if (!response.ok) throw new Error(`status ${response.status}`);
    render(await response.json());
  } catch (error) {
    notice.textContent = `Status unavailable: ${error.message}`;
  }
}

function render(data) {
  registry.replaceChildren();
  const caddy = document.querySelector('#caddy');
  caddy.className = `gateway ${data.caddy.reachable && data.caddy.in_sync ? 'up' : 'warn'}`;
  caddy.textContent = !data.caddy.reachable
    ? 'CADDY OFFLINE'
    : data.caddy.error
      ? 'CADDY CONFIG ERROR'
      : `CADDY ${data.caddy.in_sync ? 'SYNCED' : 'DRIFT'} · ${data.caddy.server || 'unknown'}`;
  caddy.title = data.caddy.error || '';
  document.querySelector('#summary').textContent = `${data.services.length} services · ${data.workspaces.length} workspaces`;

  const shared = data.services.filter(service => !service.workspace_id);
  if (shared.length) registry.append(group('Shared services', 'persistent', shared));
  for (const workspace of data.workspaces) {
    const services = data.services.filter(service => service.workspace_id === workspace.id);
    registry.append(group(`${workspace.name}.${workspace.project}`, workspace.path, services, workspace.stale));
  }
}

function group(name, detail, services, stale = false) {
  const section = document.createElement('section');
  section.className = `group${stale ? ' stale' : ''}`;
  const title = document.createElement('div');
  title.className = 'group-title';
  title.innerHTML = `<h2></h2><span></span>`;
  title.querySelector('h2').textContent = stale ? `${name} [STALE]` : name;
  title.querySelector('span').textContent = detail;
  section.append(title);
  for (const service of services) section.append(serviceCard(service));
  return section;
}

function serviceCard(service) {
  const card = template.content.firstElementChild.cloneNode(true);
  card.querySelector('.state').classList.add(service.state);
  card.querySelector('h3').textContent = service.name;
  const url = card.querySelector('.url');
  url.textContent = service.url || 'No route';
  if (service.url) url.href = service.url;
  const aliases = card.querySelector('.aliases');
  for (const alias of service.aliases.slice(1)) {
    const link = document.createElement('a');
    link.href = alias;
    link.target = '_blank';
    link.rel = 'noreferrer';
    link.textContent = alias;
    aliases.append(link);
  }
  if (!aliases.childElementCount) aliases.remove();
  card.querySelector('.target').textContent = service.target;
  const open = card.querySelector('.open');
  if (service.url) {
    open.href = service.url;
  } else {
    open.remove();
  }
  card.querySelector('.copy').addEventListener('click', async event => {
    await navigator.clipboard.writeText(service.url || service.target);
    event.currentTarget.textContent = 'Copied';
    setTimeout(() => { event.currentTarget.textContent = 'Copy'; }, 900);
  });
  return card;
}

async function mutate(path) {
  notice.textContent = 'Working...';
  const response = await fetch(path, { method: 'POST', headers: { 'X-Chappai-Token': token } });
  const result = await response.json();
  notice.textContent = result.error || (result.ok ? 'Complete' : 'Operation failed');
  await load();
}

document.querySelector('#sync').addEventListener('click', () => mutate('/api/caddy/sync'));
document.querySelector('#cleanup').addEventListener('click', () => {
  if (window.confirm('Remove all stale workspace registrations and their routes?')) mutate('/api/cleanup');
});

load();
setInterval(load, 5000);
