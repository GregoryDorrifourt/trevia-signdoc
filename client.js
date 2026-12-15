const $=s=>document.querySelector(s)
const secret=location.hash.slice(1)
history.replaceState(null,'','/')
const message=text=>$('output').textContent=text
async function api(path,data){
  const res=await fetch('/'+path,{method:'POST',headers:{'X-SignDoc':secret},body:JSON.stringify(data)})
  if(!res.ok) throw Error(await res.text()||'Lien invalide. Rouvrez l’invitation.')
  return path==='pdf'?res.blob():res.json()
}
async function start(){
  const info=await api('info')
  const live=info.simulation===false
  if(!live)$('header small').textContent='Simulation · Sans engagement'
  $('button').textContent=live?'Recevoir mon code par SMS':'Obtenir un code de test'
  const pdf=await api('pdf')
  const bytes=await crypto.subtle.digest('SHA-256',await pdf.arrayBuffer())
  const sha256=Array.from(new Uint8Array(bytes),v=>v.toString(16).padStart(2,'0')).join('')
  if(sha256!==info.sha256)throw Error('Document incohérent.')
  $('iframe').src=$('#pdf').href=URL.createObjectURL(pdf)
  $('span').textContent=info.consent
  $('#submit').textContent=info.type==='BAT'?'Signer le BAT':'Signer le devis'
  $('main').hidden=$('form').hidden=false
  $('button').onclick=async()=>{
    const button=$('button')
    button.disabled=true
    try{
      await api('otp')
      message(live?'Code envoyé par SMS, valable 5 minutes.':info.simulation
        ?'Actualisez le suivi dans l’atelier pour lire le code de test. Validité 5 minutes.'
        :'Code disponible dans le terminal pendant 5 minutes.')
      $('#otp').focus()
    }catch(e){message(e.message)}finally{button.disabled=false}
  }
  $('form').onsubmit=async e=>{
    e.preventDefault()
    try{
      const result=await api('sign',{name:$('#fullname').value,consent:info.consent,sha256,code:$('#otp').value})
      $('#receipt').href=URL.createObjectURL(new Blob([JSON.stringify(result,null,2)],{type:'application/json'}))
      $('#receipt').hidden=false
      $('form').hidden=true
      $('#receipt').download='accord-'+info.id+'.json'
      $('#receipt').textContent='Télécharger le relevé'
      message((live?'Accord enregistré.':'Simulation terminée.')+' Enregistrez le relevé avant de quitter cette page.')
    }catch(e){message(e.message)}
  }
}
start().catch(e=>message(e.message))
