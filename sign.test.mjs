import test from 'node:test'
import assert from 'node:assert/strict'
import {invitation} from './sign.mjs'
function setup(){
 let now=0,otp
 const doc=invitation(Buffer.from('%PDF-test'),'BAT','test',(_,v)=>otp=v,()=>now)
 doc.request()
 const data={...doc.info,name:'Test',code:otp}
 return {doc,data,tick:n=>now+=n}
}
test('version et consentement puis usage unique',()=>{
 const {doc,data}=setup()
 assert.throws(()=>doc.sign({...data,sha256:'autre'}))
 assert.throws(()=>doc.sign({...data,consent:''}))
 assert.equal(doc.sign(data).name,'Test')
 assert.throws(()=>doc.sign(data))
})
test('expiration et fréquence',()=>{
 const {doc,data,tick}=setup()
 assert.throws(()=>doc.request())
 tick(300000)
 assert.throws(()=>doc.sign(data))
 tick(86400000)
 assert.throws(()=>doc.request())
})
test('cinq erreurs bloquent même le bon code',()=>{
 const {doc,data}=setup()
 for(let n=0;n<5;n++)assert.throws(()=>doc.sign({...data,code:data.code==='000000'?'111111':'000000'}))
 assert.throws(()=>doc.sign(data),/bloquée/)
})
