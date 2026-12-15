import test from 'node:test'
import assert from 'node:assert/strict'
import {atelier} from './atelier.mjs'
import {token} from './sign.mjs'

function setup(){
  const admin=token()
  let code
  const server=atelier('http://127.0.0.1:3082',admin,(_,value)=>code=value)
  const origin='http://127.0.0.1:3082'
  const post=async(path,key=admin,body,source=origin)=>{
    const request=new Request(origin+'/'+path,{
      method:'POST',headers:{origin:source,authorization:'Bearer '+key},body})
    const req=[Buffer.from(await request.arrayBuffer())]
    Object.assign(req,{method:'POST',url:'/'+path,headers:{host:new URL(origin).host,...Object.fromEntries(request.headers)}})
    let status,result
    await server.listeners('request')[0](req,{
      setHeader(){},writeHead(value){status=value},end(value){result=new Response(value,{status})}
    })
    return result
  }
  const list=async()=>await (await post('admin/list')).json()
  const form=new FormData()
  for(const [k,v] of Object.entries({email:'test@example.invalid',phone:'0600000000',message:'Bonjour',type:'DEVIS',ref:'DEV1'}))form.set(k,v)
  return {post,list,form,admin,getCode:()=>code}
}

test('remplacement explicite et invalidation du code précédent',async()=>{
  const {post,list,form,admin,getCode}=setup()
  const create=()=>post('admin/create',admin,form)
  form.set('pdf',new Blob(['%PDF-v1']),'v1.pdf')
  await create()
  const [old]=await list()
  const key=old.link.split('#')[1]
  await post('otp',key)
  const data=JSON.stringify({...old,name:'Test',code:getCode()})
  form.set('ref','dev1')
  const conflict=await create()
  assert.equal(conflict.status,409)
  assert.equal((await conflict.json()).id,old.id)
  form.set('replace',old.id)
  form.set('pdf',new Blob(['invalid']),'bad.pdf')
  assert.equal((await create()).status,400)
  assert.equal((await post('pdf',key)).status,200)
  form.set('pdf',new Blob(['%PDF-v2']),'v2.pdf')
  assert.equal((await create()).status,200)
  assert.equal((await create()).status,409)
  assert.equal((await post('sign',key,data)).status,410)
  assert.equal((await post('pdf',key)).status,410)
  const items=await list()
  assert.deepEqual(items.map(i=>i.status),['En attente','Annulée'])
  assert.equal(await (await post('pdf',items[0].link.split('#')[1])).text(),'%PDF-v2')
})

test('atelier et client via le gestionnaire HTTP',async ()=>{
  const {post,list,form,admin,getCode}=setup()
  form.set('pdf',new Blob(['texte']),'test.pdf')
  assert.equal((await post('admin/create',admin,form)).status,400)
  form.set('pdf',new Blob(['%PDF-test']),'test.pdf')
  assert.equal((await post('admin/create',admin,form)).status,200)
  form.set('type','BAT')
  assert.equal((await post('admin/create',admin,form)).status,200)
  const [bat,devis]=await list()
  const key=bat.link.split('#')[1]
  assert.equal((await post('admin/list',key)).status,403)
  assert.equal((await post('pdf',key,null,'https://example.org')).status,403)
  assert.equal(await (await post('pdf',key)).text(),'%PDF-test')
  await post('otp',key)
  const data=JSON.stringify({...bat,name:'Test',code:getCode()})
  assert.equal((await post('sign',key,data)).status,200)
  assert.equal((await post('sign',key,data)).status,400)
  assert.equal((await list())[0].receipt.name,'Test')
  assert.equal((await post('admin/revoke',admin,JSON.stringify({id:devis.id}))).status,200)
  assert.equal((await post('pdf',devis.link.split('#')[1])).status,410)
  assert.deepEqual((await list()).map(r=>r.status),['Signée','Annulée'])
})

test('les deux interfaces chargent le thème et le logo locaux',async()=>{
  const server=atelier('http://127.0.0.1:3081',token(),()=>{})
  const handle=server.listeners('request')[0]
  for(const [url,mime] of [['/','text/html'],['/atelier.html','text/html'],['/theme.css','text/css'],['/trevia.webp','image/webp']]){
    let content
    await handle({method:'GET',url,headers:{host:'127.0.0.1:3081'}},{
      setHeader(){},
      writeHead(status,headers){
        assert.equal(status,200)
        assert.equal(headers['Content-Type'].split(';')[0],mime)
      },
      end(data){content=data}
    })
    assert.ok(content.length)
    if(mime==='text/html'){
      assert.ok(content.includes('href="/theme.css"'))
      assert.ok(content.includes('src="/trevia.webp"'))
    }
  }
})
