import {randomBytes,createHash} from 'node:crypto'
const secret=()=>randomBytes(32).toString('hex')
const admin=secret()
console.log('admin_hash =',createHash('sha256').update(admin).digest('hex'))
console.log('key =',secret())
console.log('Lien privé à conserver dans le gestionnaire de mots de passe : /atelier.html#'+admin)
