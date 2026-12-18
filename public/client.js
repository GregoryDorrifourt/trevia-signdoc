'use strict';
const $=s=>document.querySelector(s),token=location.hash.slice(1);
history.replaceState(null,'',location.pathname);
let session='',info=null,original=null,objectUrl='',termsVerified=false;
const notify=(text,error=false)=>{const o=$('#notice');o.textContent=text;o.dataset.error=String(error)};
async function api(action,data={},binary=false){
 const r=await fetch('/api/client/'+action,{method:'POST',headers:{'X-SignDoc':token,'X-Verification':session,'Content-Type':'application/json'},body:JSON.stringify(data),credentials:'omit'});
 if(!r.ok){const j=await r.json().catch(()=>({}));throw Error(j.error||'Accès indisponible ('+r.status+'). Rouvrez votre invitation.')}
 return binary?r.blob():r.json();
}
function dl(blob,name){const u=URL.createObjectURL(blob),a=document.createElement('a');a.href=u;a.download=name;document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(u),1000)}
async function busy(button,fn){button.disabled=true;try{await fn()}catch(e){notify(e.message,true)}finally{button.disabled=false}}
async function start(){
 if(!token)throw Error('Ouvrez le lien personnel reçu par e-mail.');
 const d=await api('info');$('#mode').hidden=!d.simulation;$('#mode').textContent='Simulation — sans engagement';$('#verify').hidden=false;
 $('#send').onclick=()=>busy($('#send'),async()=>{await api('otp');notify(d.simulation?'Code disponible dans l’atelier de test.':'Code demandé par SMS, valable 5 minutes.');$('#code').focus()});
}
$('#otpForm').onsubmit=e=>{e.preventDefault();busy(e.target.querySelector('button'),async()=>{
 const v=await api('verify',{code:$('#code').value});session=v.session;info=v.info;
 original=await api('original',{},true);const digest=await crypto.subtle.digest('SHA-256',await original.arrayBuffer());
 const sum=Array.from(new Uint8Array(digest),n=>n.toString(16).padStart(2,'0')).join('');if(sum!==info.sha256)throw Error('Empreinte du PDF incohérente.');
 objectUrl=URL.createObjectURL(original);$('#pdf').src=objectUrl;$('#docTitle').textContent=info.type+' · '+info.ref;$('#consent').textContent=info.consent;
 if(info.type==='DEVIS'){
   $('#signButton').textContent='Accepter le devis avec obligation de paiement';
   $('#termsBlock').hidden=false;$('#acceptTerms').required=true;$('#getTerms').hidden=!info.termsSha256;
   if(!info.termsSha256 && info.status!=='Signée') throw Error('Ce devis ancien ne dispose pas de CGV. Demandez une nouvelle invitation.');
 }
 $('#verify').hidden=true;$('#document').hidden=false;if(info.status==='Signée'){$('#sign').hidden=true;$('#done').hidden=false;notify('Votre document signé est disponible.')}else{notify('Vérification réussie. Consultez le PDF avant de donner votre accord.')}
})};
$('#original').onclick=()=>{if(original)dl(original,'document-original.pdf')};
async function downloadTerms(){const blob=await api('terms',{},true);const digest=await crypto.subtle.digest('SHA-256',await blob.arrayBuffer());const sum=Array.from(new Uint8Array(digest),n=>n.toString(16).padStart(2,'0')).join('');if(sum!==info.termsSha256)throw Error('Empreinte des CGV incohérente.');dl(blob,'CGV.pdf');termsVerified=true;$('#acceptTerms').disabled=false}
$('#viewTerms').onclick=()=>busy($('#viewTerms'),downloadTerms);
$('#getTerms').onclick=()=>busy($('#getTerms'),downloadTerms);
$('#sign').onsubmit=e=>{e.preventDefault();if(!$('#agree').checked)return;if(info.type==='DEVIS'&&(!termsVerified||!$('#acceptTerms').checked)){notify('Téléchargez et acceptez les CGV avant de confirmer.',true);return;}busy($('#signButton'),async()=>{
 const result=await api('sign',{name:$('#fullname').value,consent:info.consent,sha256:info.sha256,terms_sha256:info.termsSha256||'',terms_accepted:info.type==='DEVIS'&&$('#acceptTerms').checked});$('#sign').hidden=true;$('#done').hidden=false;notify(info.simulation?'Simulation terminée. Aucun engagement réel.':result.confirmationState==='accepted'?'Accord enregistré. La confirmation a été acceptée par notre service de messagerie.':'Accord enregistré. Envoi du mail non confirmé : téléchargez votre copie et le relevé.');
})};
$('#signedPdf').onclick=()=>busy($('#signedPdf'),async()=>dl(await api('signed',{},true),'document-accord.pdf'));
$('#receipt').onclick=()=>busy($('#receipt'),async()=>dl(await api('receipt',{},true),'preuve-signdoc.json'));
window.addEventListener('pagehide',()=>{if(objectUrl)URL.revokeObjectURL(objectUrl)});
start().catch(e=>notify(e.message,true));
