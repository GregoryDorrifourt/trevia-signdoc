'use strict';
const $=s=>document.querySelector(s);
let token='',items=[];
const notify=(text,error=false)=>{const o=$('#notice');o.textContent=text;o.dataset.error=String(error)};
async function api(action,data={},binary=false){
 const form=data instanceof FormData;
 const r=await fetch('/api/admin/'+action,{method:'POST',headers:{'X-SignDoc':token,...(!form&&{'Content-Type':'application/json'})},body:form?data:JSON.stringify(data),credentials:'omit'});
 if(!r.ok){const j=await r.json().catch(()=>({}));const e=new Error(j.error||'Requête refusée ('+r.status+').');e.status=r.status;e.data=j;throw e}
 return binary?r.blob():r.json();
}
function el(tag,text,parent,cls){const n=document.createElement(tag);if(text!=null)n.textContent=text;if(cls)n.className=cls;if(parent)parent.append(n);return n}
function btn(parent,title,fn,cls='secondary'){const b=el('button',title,parent,cls);b.type='button';b.onclick=async()=>{b.disabled=true;try{await fn()}catch(e){notify(e.message,true)}finally{b.disabled=false}};return b}
function dl(blob,name){const u=URL.createObjectURL(blob),a=el('a',null,document.body);a.href=u;a.download=name;a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(u),1000)}
function emailPreview(box,item){
  const details=el('details',null,box);
  el('summary','Aperçu du mail',details);
  el('p','À : '+item.email,details);
  el('p','Objet : Trevia Lab · '+item.type+' '+item.ref+' à signer',details);
  details.ontoggle=()=>{
    if(!details.open || details.querySelector('iframe'))return;
    const frame=document.createElement('iframe');
    frame.name='preview-'+item.id;
    frame.className='mail-preview';
    frame.title='Aperçu du mail pour '+item.ref;
    frame.setAttribute('sandbox','');
    details.append(frame);
    const form=el('form',null,details);
    form.hidden=true;
    form.method='post';
    form.action='/api/admin/preview';
    form.target=frame.name;
    form.addEventListener('formdata',event=>{
      event.formData.set('id',item.id);
      event.formData.set('token',token);
    });
    form.submit();
    form.remove();
  };
}
function render(){
 const list=$('#list');list.replaceChildren();const q=$('#filter').value.toLowerCase();
 $('#pending').textContent=items.filter(i=>i.status==='En attente').length;$('#signed').textContent=items.filter(i=>i.status==='Signée').length;$('#other').textContent=items.length-Number($('#pending').textContent)-Number($('#signed').textContent);
 const visible=items.filter(i=>[i.type,i.ref,i.email,i.status].join(' ').toLowerCase().includes(q));
 if(!visible.length){el('p',q?'Aucun résultat.':'Aucune invitation créée.',list,'muted');return}
 for(const i of visible){
   const box=el('article',null,list,'card'),head=el('div',null,box,'card-head');el('h3',i.type+' · '+i.ref,head);const badge=el('span',i.status,head,'status');badge.dataset.state=i.status;
   el('p',i.email+' · '+(i.phone || 'Mobile à vérifier'),box);el('p','Créée le '+new Date(i.created).toLocaleString('fr-FR'),box);
   const actions=el('div',null,box,'actions');btn(actions,'Original PDF',async()=>dl(await api('original',{id:i.id},true),'original.pdf'));
   if(i.termsSha256)btn(actions,'CGV',async()=>dl(await api('terms',{id:i.id},true),'CGV.pdf'));
   if(i.status==='Signée'){el('p','Accord enregistré le '+new Date(i.signedAt).toLocaleString('fr-FR'),box);el('p',({'accepted':'Confirmation acceptée par Brevo','simulation':'Confirmation simulée — aucun envoi','reserved':'Confirmation réservée, état à vérifier','uncertain':'Confirmation non confirmée — vérifier Brevo'})[i.confirmationState]||'Aucune confirmation enregistrée (ancienne version)',box);btn(actions,'PDF annoté',async()=>dl(await api('signed',{id:i.id},true),'accord.pdf'));btn(actions,'Preuve JSON',async()=>dl(await api('receipt',{id:i.id},true),'preuve.json'))}
   if(i.link){
     if(i.status==='En attente') emailPreview(box,i);
     const link=el('a','Ouvrir le lien',actions,'button secondary');link.href=i.link;link.target='_blank';link.rel='noopener noreferrer';
     btn(actions,'Copier le lien',async()=>{await navigator.clipboard.writeText(i.link);notify('Lien copié.')});
     if(!i.simulation && i.status==='En attente'){
       if(i.mailState==='none')btn(actions,'Envoyer le mail',async()=>{if(confirm('Envoyer '+i.ref+' à '+i.email+' ?')){try{await api('send',{id:i.id});notify('Demande acceptée par le prestataire.')}finally{await refresh()}}},'');
       else el('p',i.mailState==='accepted'?'Envoi accepté par Brevo.':'Envoi réservé ou non confirmé : vérifier Brevo.',box);
     }
     if(i.testCode)el('p','Code test : '+i.testCode,box,'code');
     if(i.status==='En attente')btn(actions,'Annuler',async()=>{if(confirm('Invalider cette invitation ?')){await api('revoke',{id:i.id});await refresh()}},'danger');
   }
 }
}
async function refresh(){const d=await api('list');items=d.items;$('#mode').textContent=d.simulation?'Simulation — aucun envoi':'Envois réels';$('#mode').hidden=false;render()}
$('#login').onsubmit=async e=>{e.preventDefault();token=$('#secret').value.trim();const b=e.target.querySelector('button');b.disabled=true;try{await refresh();$('#login').hidden=true;$('#dashboard').hidden=false;$('#logout').hidden=false;$('#secret').value='';notify('')}catch(e){token='';notify(e.message,true)}finally{b.disabled=false}};
$('#logout').onclick=()=>{token='';items=[];location.reload()};
$('#filter').oninput=render;$('#refresh').onclick=()=>refresh().catch(e=>notify(e.message,true));
function updateTerms(){const isQuote=$('#create [name=type]').value==='DEVIS';$('#termsUpload').hidden=!isQuote;const input=$('#termsUpload input');input.required=isQuote;input.disabled=!isQuote;if(!isQuote)input.value=''}
$('#create [name=type]').onchange=updateTerms;updateTerms();
$('#create').onsubmit=async e=>{e.preventDefault();const f=e.target,b=f.querySelector('button');b.disabled=true;const data=new FormData(f);try{
 try{await api('create',data)}catch(e){if(e.status!==409||!e.data.id)throw e;if(!confirm('Une invitation existe : remplacer et invalider l’ancien lien ?'))return;data.set('replace',e.data.id);await api('create',data)}
 f.reset();updateTerms();notify('Invitation créée. Vérifiez le message avant tout envoi.');await refresh();
 }catch(e){notify(e.message,true)}finally{b.disabled=false}};
window.addEventListener('focus',()=>{if(token)refresh().catch(()=>{})});
