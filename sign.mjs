import {createHash,randomBytes,randomInt,createHmac,timingSafeEqual} from 'node:crypto'
export const token=()=>randomBytes(32).toString('hex')
export const hash=data=>createHash('sha256').update(data).digest('hex')
export function invitation(pdf,type,recipient,deliver,clock=Date.now){
  if(!['BAT','DEVIS'].includes(type)||!recipient||pdf.subarray(0,5).toString()!=='%PDF-') throw Error('PDF, type ou destinataire invalide')
  const document=Buffer.from(pdf)
  const created=clock()
  const info={id:token(),type,sha256:hash(document),created,expires:created+86400000,
    consent:type==='BAT'?'Je valide ce bon à tirer et autorise la fabrication selon cette version.':'J’accepte ce devis, son prix et ses conditions. Bon pour accord.'}
  const key=randomBytes(32)
  const digest=code=>createHmac('sha256',key).update(info.id+code).digest()
  let challenge,until,last=-Infinity,sends=0,attempts=0,signed=false
  function check(){
    if(signed||clock()>=info.expires||attempts>=5) throw Error('Invitation expirée, utilisée ou bloquée.')
  }
  return {
    info:Object.freeze(info),
    status(){return signed?"Signée":attempts>=5?"Bloquée":clock()>=info.expires?"Expirée":"En attente"},
    read(){check();return Buffer.from(document)},
    request(){
      check()
      if(sends>=4||clock()-last<60000) throw Error('Attendez une minute entre deux codes. Maximum de quatre envois.')
      const code=String(randomInt(1000000)).padStart(6,'0')
      last=clock(); sends++; until=last+300000; challenge=digest(code)
      deliver(recipient,code)
    },
    sign({name,consent,sha256,code}){
      check()
      if(typeof name!=='string'||name.trim().length<3||name.length>120||consent!==info.consent||sha256!==info.sha256) throw Error('Vérifiez le nom, le document et votre accord.')
      if(!challenge||clock()>=until) throw Error('Demandez un nouveau code.')
      if(typeof code!=='string'||!/^\d{6}$/.test(code)||!timingSafeEqual(challenge,digest(code))){
        attempts++; throw Error('Code incorrect.')
      }
      signed=true; challenge=null
      return {...info,recipient,name:name.trim(),otpRequested:last,signedAt:clock(),channel:'simulation locale'}
    }
  }
}
