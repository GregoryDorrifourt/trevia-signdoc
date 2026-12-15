import {serveTheme} from './theme.mjs'
import http from 'node:http'
import {readFileSync} from 'node:fs'
import {invitation,token,hash} from './sign.mjs'
const [file,type]=process.argv.slice(2)
const doc=invitation(readFileSync(file),type,'demo@example.invalid',(_,code)=>console.log('OTP de test',code))
const secret=token()
const origin='http://127.0.0.1:3080'
const page=readFileSync(new URL('./index.html',import.meta.url))
const script=readFileSync(new URL('./client.js',import.meta.url))
http.createServer(async(req,res)=>{
  res.setHeader('Cache-Control','no-store')
  res.setHeader('Referrer-Policy','no-referrer')
  res.setHeader('X-Content-Type-Options','nosniff')
  res.setHeader('Content-Security-Policy',"default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; frame-src blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'")
  function send(mime,data,status=200){res.writeHead(status,{'Content-Type':mime});res.end(data)}
  try{
    if(req.headers.host!==origin.slice(7)) return send('text/plain','',403)
    if(serveTheme(req,res))return
    if(req.method==='GET'&&req.url==='/') return send('text/html; charset=utf-8',page)
    if(req.method==='GET'&&req.url==='/client.js') return send('text/javascript',script)
    if(req.method!=='POST'||req.headers.origin!==origin||hash(req.headers['x-signdoc'] ? 'Bearer '+req.headers['x-signdoc'] : req.headers.authorization||'')!==hash('Bearer '+secret)) return send('text/plain','',403)
    let body=''
    req.setEncoding('utf8')
    for await(const part of req){body+=part;if(body.length>4096)throw Error('Requête trop longue')}
    if(req.url==='/pdf') return send('application/pdf',doc.read())
    if(req.url==='/info') return send('application/json',JSON.stringify(doc.info))
    if(req.url==='/otp'){doc.request();return send('application/json','{}')}
    if(req.url==='/sign')return send('application/json',JSON.stringify(doc.sign(JSON.parse(body))))
    send('text/plain','',404)
  }catch(e){send('text/plain; charset=utf-8',e instanceof SyntaxError?'Format invalide':e.message,400)}
}).listen(3080,'127.0.0.1',()=>console.log(origin+'/#'+secret))
