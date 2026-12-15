// Exécuter uniquement sur une instance de recette dédiée en mode simulation.
import assert from 'node:assert/strict'
import {randomUUID,createHash} from 'node:crypto'
import {readFileSync} from 'node:fs'

const url=new URL(readFileSync(0,'utf8').trim())
const admin=url.hash.slice(1)
assert.equal(url.protocol,'https:')
assert.equal(url.pathname,'/atelier.html')
assert.match(admin,/^[a-f0-9]{64}$/)
const {origin}=url
async function post(route,secret,body,status=200){
  const res=await fetch(origin+'/'+route,{
    method:'POST',redirect:'error',headers:{Origin:origin,'X-SignDoc':secret},
    body:body instanceof FormData?body:JSON.stringify(body)
  })
  assert.equal(res.status,status,route+' · HTTP '+res.status)
  if(status>=400 && status!==409)return
  return route==='pdf'?res.text():res.json()
}
async function list(){
  const data=await post('admin/list',admin)
  assert.equal(data.simulation,true,'Test interdit hors simulation')
  return data.items
}
await list()
await post('admin/list','invalid',null,403)
const form=new FormData()
const ref='TEST-'+randomUUID()
const pdf='%PDF-1.4\n% Simulation SignDoc\n%%EOF'
for(const [key,value] of Object.entries({ref,type:'BAT',email:'demo@example.invalid',phone:'0600000000',message:'Test technique'}))form.set(key,value)
form.set('pdf',new Blob([pdf],{type:'application/pdf'}),'simulation.pdf')
const create=()=>post('admin/create',admin,form)
const first=await create()
const lookup=async id=>(await list()).find(row=>row.id===id)
const token=async id=>new URL((await lookup(id)).link).hash.slice(1)
const old=await token(first.id)
const conflict=await post('admin/create',admin,form,409)
assert.equal(conflict.id,first.id)
form.set('replace',first.id)
const {id}=await create()
await post('pdf',old,null,410)
const secret=await token(id)
await post('admin/list',secret,null,403)
const info=await post('info',secret)
assert.equal(await post('pdf',secret),pdf)
assert.equal(info.sha256,createHash('sha256').update(pdf).digest('hex'))
await post('otp',secret)
await post('otp',secret,null,429)
const code=(await lookup(id)).testCode
assert.match(code,/^\d{6}$/)
const data={name:'Test SignDoc',sha256:info.sha256,consent:info.consent,code}
await post('sign',secret,{...data,code:'invalid'},400)
const receipt=await post('sign',secret,data)
await post('sign',secret,data,410)
assert.deepEqual((await lookup(id)).receipt,receipt)
form.delete('replace')
const last=await create()
const revoked=await token(last.id)
await post('admin/revoke',admin,last)
await post('pdf',revoked,null,410)
console.log('Simulation PHP validée. Trois demandes fictives conservées pour '+ref)
