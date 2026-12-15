const secret=location.hash.slice(1)
history.replaceState(null,'',location.pathname)
const form=document.querySelector('form')
const list=document.querySelector('aside')
const notify=text=>document.querySelector('output').textContent=text
async function api(action,body){
  const res=await fetch('/admin/'+action,{method:'POST',headers:{Authorization:'Bearer '+secret},body})
  if(action==='create' && res.status===409 && res.headers.get('content-type')==='application/json'){
    const {id,type,ref,email}=await res.json()
    if(!confirm('Une invitation existe déjà pour '+type+' '+ref+' ('+email+'). Remplacer le document et invalider immédiatement l’ancien lien et son code ?'))
      throw Error('Invitation existante conservée.')
    body.set('replace',id)
    return api(action,body)
  }
  if(!res.ok)throw Error(res.status===403?'Rouvrez le lien atelier du terminal.':await res.text())
  return res.json()
}
function add(parent,tag,text){
  const node=document.createElement(tag)
  node.textContent=text
  parent.append(node)
  return node
}
function card(item){
  const box=add(list,'article','')
  add(box,'strong',item.status)
  add(box,'h3',item.type+' · '+item.ref)
  add(box,'p',item.email+' · '+item.phone)
  const date=t=>new Date(t).toLocaleString('fr-FR')
  if(item.receipt){
    add(box,'p','Accord de '+item.receipt.name+' le '+date(item.receipt.signedAt))
    const a=add(box,'a','Télécharger le relevé')
    a.href='data:application/json;charset=utf-8,'+encodeURIComponent(JSON.stringify(item.receipt,null,2))
    a.download='accord-'+item.id+'.json'
  }
  if(!item.link)return
  add(box,'small','Valable jusqu’au '+date(item.expires))
  const details=add(box,'details','')
  add(details,'summary','Aperçu du mail')
  add(details,'pre',`À : ${item.email}
Objet : Trevia Lab · ${item.type} ${item.ref} à signer

${item.message}

${item.link}

TREVIA LAB
Objets personnalisés · Cadeaux d’entreprise
06 49 50 80 97
https://www.trevialab.fr`)
  const a=add(box,'a','Tester le lien client')
  a.href=item.link
  a.target='_blank'
  a.rel='noopener'
  add(box,'button','Annuler').onclick=async()=>{
    if(!confirm('Invalider le lien de '+item.ref+' ?'))return
    try{await api('revoke',JSON.stringify({id:item.id}));await refresh()}catch(e){notify(e.message)}
  }
}
async function refresh(){
  try{
    const items=await api('list')
    list.textContent=items.length?'':'Aucune invitation créée.'
    items.forEach(card)
  }catch(e){notify(e.message)}
}
form.onsubmit=async e=>{
  e.preventDefault()
  const button=form.querySelector('button')
  button.disabled=true
  try{
    await api('create',new FormData(form))
    form.reset()
    notify('Invitation créée. Ouvrez le lien client pour tester la signature.')
    await refresh()
  }catch(e){notify(e.message)}finally{button.disabled=false}
}
document.querySelector('#refresh').onclick=refresh
window.addEventListener('focus',refresh)
refresh()
