import {atelier} from './atelier.mjs'
import {token} from './sign.mjs'
const origin='http://127.0.0.1:3081'
const admin=token()
atelier(origin,admin,(phone,code)=>console.log('Simulation SMS · …'+phone.slice(-4),code))
  .listen(3081,'127.0.0.1',()=>console.log(origin+'/atelier.html#'+admin))
