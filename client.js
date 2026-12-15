const $=s=>document.querySelector(s)
const secret=location.hash.slice(1)
history.replaceState(null,'','/')
const message=text=>$('output').textContent=text
async function api(path,data){
  const res=await fetch('/'+path,{method:'POST',headers:{Authorization:'Bearer '+secret},body:JSON.stringify(data)})
  if(!res.ok) throw Error(await res.text()||'Lien invalide. Rouvrez l’invitation.')
  return path==='pdf'?res.blob():res.json()
}
async function start(){
  const info=await api('info')
  const pdf=await api('pdf')
  const bytes=await crypto.subtle.digest('SHA-256',await pdf.arrayBuffer())
  const sha256=Array.from(new Uint8Array(bytes),v=>v.toString(16).padStart(2,'0')).join('')
  if(sha256!==info.sha256)throw Error('Document incohérent.')
  $('iframe').src=$('#pdf').href=URL.createObjectURL(pdf)
  $('span').textContent=info.consent
  $('#submit').textContent=info.type==='BAT'?'Signer le BAT':'Signer le devis'
  $('main').hidden=$('form').hidden=false
  $('button').onclick=async()=>{
    try{await api('otp');message('Code disponible dans le terminal pendant 5 minutes.');$('#otp').focus()}catch(e){message(e.message)}
  }
  $('form').onsubmit=async e=>{
    e.preventDefault()
    try{
      const result=await api('sign',{name:$('#fullname').value,consent:info.consent,sha256,code:$('#otp').value})
      $('#receipt').href=URL.createObjectURL(new Blob([JSON.stringify(result,null,2)],{type:'application/json'}))
      $('#receipt').hidden=false
      $('form').hidden=true
      message('Simulation terminée. Enregistrez le relevé avant de quitter cette page.')
    }catch(e){message(e.message)}
  }
}
start().catch(e=>message(e.message))
