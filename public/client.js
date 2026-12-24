'use strict';
const $=s=>document.querySelector(s),token=location.hash.slice(1)||history.state?.invitation;
history.replaceState(token ? {invitation:token} : null,'',location.pathname);
let session='',info=null,original=null,objectUrl='',termsVerified=false;
function notify(text,kind='info') {
  const notice=$('#notice');
  notice.dataset.kind=kind;
  notice.textContent=text;
}
async function api(action,data={},binary=false){
 const r=await fetch('/api/client/'+action,{method:'POST',headers:{'X-SignDoc':token,'X-Verification':session,'Content-Type':'application/json'},body:JSON.stringify(data),credentials:'omit'});
 if(!r.ok){const j=await r.json().catch(()=>({}));throw Object.assign(Error(j.error||'Accès indisponible ('+r.status+'). Rouvrez votre invitation.'),{status:r.status})}
 return binary?r.blob():r.json();
}
function dl(blob,name){const u=URL.createObjectURL(blob),a=document.createElement('a');a.href=u;a.download=name;document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(u),1000)}
async function busy(button,fn){button.disabled=true;try{await fn()}catch(e){notify(e.message,'error')}finally{button.disabled=false}}
const send = $('#send'), verify = $('#checkCode'), code = $('#code'), countdown = $('#countdown');
const mobile = $('#mobile'), mobileField = $('#mobileField');
let edited = false;
mobile.oninput = () => {
  edited = true;
  updateButtons();
};
let retryAt = null, expiresAt = null, timer, sending = false, checking = false, locked = false;
function displayTime(seconds) {
  const pad = n => String(n).padStart(2, '0');
  return [seconds >= 3600 ? pad(Math.floor(seconds / 3600)) : null,
    pad(Math.floor(seconds / 60) % 60), pad(seconds % 60)].filter(Boolean).join(':');
}
function updateButtons() {
  const now = performance.now();
  const wait = retryAt === null ? null : Math.max(0, Math.ceil((retryAt - now) / 1000));
  mobile.disabled = sending || checking;
  send.disabled = (!mobileField.hidden && !mobile.value.trim()) || locked || sending || checking || wait !== 0;
  verify.disabled = edited || locked || sending || checking || !/^\d{6}$/.test(code.value) || !(expiresAt > now);
  send.textContent = sending ? 'Envoi en cours…' : expiresAt === null ? 'Recevoir mon code' : 'Renvoyer le code';
  const text = locked || sending ? '' : wait === null ? 'Aucun autre envoi possible pour cette demande.'
    : wait ? 'Vous pourrez demander un nouveau code dans ' + displayTime(wait) + '.' : '';
  if (countdown.textContent !== text) countdown.textContent = text;
  if (!locked && !sending && !checking && expiresAt !== null && now >= expiresAt) {
    notify(retryAt === null ? 'Votre code a expiré. Contactez Trevia Lab.' : 'Votre code a expiré. Demandez un nouveau code.', 'warning');
    expiresAt = null;
  }
}
function applyState(state) {
  mobileField.hidden = Boolean(state.phoneMask);
  if (state.phoneMask) {
    mobile.value = '';
    edited = false;
  }
  $('#destination').textContent = state.phoneMask
    ? 'SMS au ' + state.phoneMask + '. Si ce numéro est incorrect, contactez Trevia Lab.'
    : state.validMs > 0
      ? 'Saisissez le code reçu. Pour corriger votre mobile, indiquez le bon numéro et demandez un nouveau code.'
      : 'Indiquez votre numéro pour recevoir le code par SMS.';
  const now = performance.now();
  retryAt = state.retryMs === null ? null : now + state.retryMs;
  expiresAt = state.validMs === null ? null : now + state.validMs;
  updateButtons();
}
async function resync() {
  try {
    const state = await api('info');
    applyState(state);
    return state;
  } catch (error) {
    retryAt = null;
    if (error.status === 410) locked = true;
    notify(error.status === 410 ? error.message : 'Impossible de vérifier le délai. Rechargez la page.', 'error');
    return null;
  }
}
async function start() {
  if (!token) throw Error('Ouvrez le lien personnel reçu par e-mail.');
  const state = await api('info');
  $('#mode').hidden = !state.simulation;
  $('#mode').textContent = 'Simulation — sans engagement';
  $('#verify').hidden = false;
  applyState(state);
  if (state.validMs > 0) notify('Un code a déjà été demandé. Saisissez le dernier code reçu.');
  timer = setInterval(updateButtons, 500);
}
code.oninput = () => {
  code.removeAttribute('aria-invalid');
  if ($('#notice').dataset.kind === 'error' && !locked) notify('');
  updateButtons();
};
code.onpaste = event => {
  const digits = event.clipboardData.getData('text').replace(/\s/g, '');
  if (/^\d{6}$/.test(digits)) {
    event.preventDefault();
    code.value = digits;
    code.oninput();
  }
};
send.onclick = async () => {
  if (send.disabled) return;
  sending = true;
  updateButtons();
  notify('Demande de code en cours…');
  try {
    await api('otp', mobileField.hidden ? {} : {phone: mobile.value});
    edited = false;
    code.value = '';
    code.removeAttribute('aria-invalid');
    const state = await resync();
    if (state) {
      notify(state.simulation ? 'Code disponible dans l’atelier de test.' :
        'Code envoyé par SMS. Il est valable ' + state.lifetimeMs / 60000 + ' minutes.', 'success');
      code.focus();
    }
  } catch (error) {
    const state = await resync();
    if (state) {
      if (error.status === 400) notify(error.message, 'error');
      else if (error.status === 429) notify(state.validMs > 0 ? 'Utilisez le dernier code reçu.' : 'Limite d’envoi atteinte.', state.validMs > 0 ? 'info' : 'warning');
      else notify('Envoi non confirmé. Si vous recevez un code, saisissez-le ici.', 'warning');
    }
  } finally {
    sending = false;
    updateButtons();
  }
};
$('#otpForm').onsubmit = async event => {
  event.preventDefault();
  updateButtons();
  if (verify.disabled) return;
  checking = true;
  updateButtons();
  try {
    const v = await api('verify', {code:code.value});
    session = v.session;
    info = v.info;
    history.replaceState(null, '', location.pathname);
    clearInterval(timer);
    code.value = '';
    await showDocument();
  } catch (error) {
    if (session) {
      locked = true;
      notify(error.message + ' Rouvrez le lien de votre invitation.', 'error');
    } else {
      const state = await resync();
      if (state && state.validMs !== 0) {
        notify(error.message, 'error');
        code.setAttribute('aria-invalid', 'true');
        code.select();
      }
    }
  } finally {
    checking = false;
    updateButtons();
  }
};
async function showDocument() {
 original=await api('original',{},true);const digest=await crypto.subtle.digest('SHA-256',await original.arrayBuffer());
 const sum=Array.from(new Uint8Array(digest),n=>n.toString(16).padStart(2,'0')).join('');if(sum!==info.sha256)throw Error('Empreinte du PDF incohérente.');
 objectUrl=URL.createObjectURL(original);$('#pdf').src=objectUrl;$('#docTitle').textContent=info.type+' · '+info.ref;$('#consent').textContent=info.consent;
 if(info.type==='DEVIS'){
   $('#signButton').textContent='Accepter le devis avec obligation de paiement';
   $('#termsBlock').hidden=false;$('#acceptTerms').required=true;$('#getTerms').hidden=!info.termsSha256;
   if(!info.termsSha256 && info.status!=='Signée') throw Error('Ce devis ancien ne dispose pas de CGV. Demandez une nouvelle invitation.');
 }
 $('#verify').hidden=true;$('#document').hidden=false;if(info.status==='Signée'){$('#sign').hidden=true;$('#done').hidden=false;notify('Votre document signé est disponible.')}else{notify('Vérification réussie. Consultez le PDF avant de donner votre accord.','success')}
}
$('#original').onclick=()=>{if(original)dl(original,'document-original.pdf')};
async function downloadTerms(){const blob=await api('terms',{},true);const digest=await crypto.subtle.digest('SHA-256',await blob.arrayBuffer());const sum=Array.from(new Uint8Array(digest),n=>n.toString(16).padStart(2,'0')).join('');if(sum!==info.termsSha256)throw Error('Empreinte des CGV incohérente.');dl(blob,'CGV.pdf');termsVerified=true;$('#acceptTerms').disabled=false}
$('#viewTerms').onclick=()=>busy($('#viewTerms'),downloadTerms);
$('#getTerms').onclick=()=>busy($('#getTerms'),downloadTerms);
$('#sign').onsubmit=e=>{e.preventDefault();if(!$('#agree').checked)return;if(info.type==='DEVIS'&&(!termsVerified||!$('#acceptTerms').checked)){notify('Téléchargez et acceptez les CGV avant de confirmer.','warning');return;}busy($('#signButton'),async()=>{
 const result=await api('sign',{name:$('#fullname').value,consent:info.consent,sha256:info.sha256,terms_sha256:info.termsSha256||'',terms_accepted:info.type==='DEVIS'&&$('#acceptTerms').checked});$('#sign').hidden=true;$('#done').hidden=false;notify(info.simulation?'Simulation terminée. Aucun engagement réel.':result.confirmationState==='accepted'?'Accord enregistré. La confirmation a été acceptée par notre service de messagerie.':'Accord enregistré. Envoi du mail non confirmé : téléchargez votre copie et le relevé.', info.simulation||result.confirmationState==='accepted'?'success':'warning');
})};
$('#signedPdf').onclick=()=>busy($('#signedPdf'),async()=>dl(await api('signed',{},true),'document-accord.pdf'));
$('#receipt').onclick=()=>busy($('#receipt'),async()=>dl(await api('receipt',{},true),'preuve-signdoc.json'));
window.addEventListener('pagehide',()=>{if(objectUrl)URL.revokeObjectURL(objectUrl)});
start().catch(e=>notify(e.message,'error'));
