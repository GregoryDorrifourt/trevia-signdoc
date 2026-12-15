import {serveTheme} from './theme.mjs'
import http from 'node:http'
import {readFileSync} from 'node:fs'
import {invitation,token,hash} from './sign.mjs'

const pages=new Map(['atelier.html','atelier.js','index.html','client.js'].map(file=>
  ['/'+file,readFileSync(new URL(file,import.meta.url))]))
const limit=10*1024*1024
export function atelier(origin,admin,deliver){
  const records=new Map()
  return http.createServer(async(req,res)=>{
    res.setHeader('Cache-Control','no-store')
    res.setHeader('Referrer-Policy','no-referrer')
    res.setHeader('X-Content-Type-Options','nosniff')
    res.setHeader('Content-Security-Policy',"default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; frame-src blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
    function send(data,status=200,mime='text/plain; charset=utf-8'){
      res.writeHead(status,{'Content-Type':mime})
      res.end(data)
    }
    const json=value=>send(JSON.stringify(value),200,'application/json')
    const path=req.url==='/'?'/index.html':req.url
    if(req.headers.host!==new URL(origin).host)return send('',403)
    if(serveTheme(req,res))return
    if(req.method==='GET'&&pages.has(path))
      return send(pages.get(path),200,path.endsWith('.js')?'text/javascript':'text/html; charset=utf-8')
    if(req.method!=='POST'||req.headers.origin!==origin)return send('',403)
    const key=hash(req.headers['x-signdoc'] ? 'Bearer '+req.headers['x-signdoc'] : req.headers.authorization||'')
    const record=records.get(key)
    const staff=path.startsWith('/admin/')
    if(staff?key!==hash('Bearer '+admin):!record)return send('Accès refusé.',403)
    try{
      const chunks=[]
      let size=0
      for await(const part of req){
        size+=part.length
        if(size>(path==='/admin/create'?limit+32768:4096))return send('Requête trop volumineuse.',413)
        chunks.push(part)
      }
      const body=Buffer.concat(chunks)
      if(path==='/admin/create'){
        if(records.size>=25)return send('Limite de 25 simulations atteinte.',409)
        let form
        try{
          form=await new Request(origin,{method:'POST',headers:{'content-type':req.headers['content-type']||''},body}).formData()
        }catch{return send('Formulaire invalide.',400)}
        const file=form.get('pdf')
        if(!(file instanceof File)||file.size>limit)return send('PDF requis, 10 Mio maximum.',400)
        const field=name=>typeof form.get(name)==='string'?form.get(name).trim():''
        const email=field('email'),phone=field('phone').replace(/[ .-]/g,''),ref=field('ref')
        const message=field('message'),type=field('type')
        if(!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)||email.length>254||!/^\+?[0-9]{8,15}$/.test(phone)||
           !ref||ref.length>80||!message||message.length>3000)return send('Vérifiez les coordonnées, la référence et le message.',400)
        const doc=invitation(Buffer.from(await file.arrayBuffer()),type,phone,deliver)
        const link=origin+'/#'+token()
        if(records.size>=25)return send('Limite atteinte.',409)
        // Aucun await entre la vérification de la version et le remplacement.
        const previous=[...records.values()].find(item=>
          !item.revoked && item.doc.status()==='En attente' && item.doc.info.type===type &&
          item.ref.toUpperCase()===ref.toUpperCase() && item.email.toLowerCase()===email.toLowerCase())
        const replace=field('replace')
        if(replace && previous?.doc.info.id!==replace)
          return send('La demande a changé. Actualisez le suivi avant de réessayer.',409)
        if(previous && !replace)
          return send(JSON.stringify({id:previous.doc.info.id,ref,type,email}),409,'application/json')
        if(previous)previous.revoked=true
        records.set(hash('Bearer '+link.split('#')[1]),{doc,ref,email,phone,message,link})
        return json({id:doc.info.id})
      }
      if(path==='/admin/list')return json([...records.values()].reverse().map(({doc,link,revoked,receipt,...fields})=>{
        const status=revoked?'Annulée':doc.status()
        return {...fields,...doc.info,status,receipt,link:status==='En attente'?link:undefined}
      }))
      if(path==='/admin/revoke'){
        const {id}=JSON.parse(body)
        const item=[...records.values()].find(v=>v.doc.info.id===id)
        if(!item||item.receipt)return send('Annulation impossible.',409)
        item.revoked=true
        return json({})
      }
      if(staff)return send('',404)
      if(record.revoked)return send('Invitation annulée.',410)
      const {doc}=record
      if(path==='/info')return json(doc.info)
      if(path==='/pdf')return send(doc.read(),200,'application/pdf')
      if(path==='/otp'){doc.request();return json({})}
      if(path==='/sign'){
        record.receipt=doc.sign(JSON.parse(body))
        return json(record.receipt)
      }
      send('',404)
    }catch(e){send(e instanceof SyntaxError||e instanceof TypeError?'Format invalide.':e.message,400)}
  })
}
