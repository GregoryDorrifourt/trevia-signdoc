"""Optional integration smoke test using httpx and reportlab. No real messages."""
import sqlite3, hashlib, os, secrets, subprocess, tempfile, time
from pathlib import Path
import httpx
http = httpx.Client(trust_env=False)
from reportlab.pdfgen import canvas

root = Path(__file__).resolve().parents[1]
exe = str(root/'target/debug/trevia-signdoc')
origin = 'http://127.0.0.1:18081'
token = secrets.token_hex(32)
with tempfile.TemporaryDirectory() as tmp:
    dest=Path(tmp); pdf=dest/'original.pdf'
    c=canvas.Canvas(str(pdf)); c.drawString(40,750,'Test fictif SignDoc'); c.save()
    env=dict(os.environ,SIGNDOC_ORIGIN=origin,SIGNDOC_MODE='simulation',SIGNDOC_ADMIN_HASH=hashlib.sha256(token.encode()).hexdigest(),SIGNDOC_KEY=secrets.token_hex(32),SIGNDOC_BIND='127.0.0.1:18081',SIGNDOC_DB=str(dest/'test.sqlite'))
    p=subprocess.Popen([exe],env=env)
    try:
        for _ in range(50):
            try:
                if http.get(origin+'/healthz',timeout=1).is_success: break
            except httpx.RequestError: pass
            time.sleep(.2)
        else: raise RuntimeError('Application indisponible')
        def post(path, headers, data={}):
            r=http.post(origin+'/api/'+path,headers=headers,json=data,timeout=10); r.raise_for_status(); return r
        admin={'Origin':origin,'X-SignDoc':token}
        with pdf.open('rb') as f:
            r=http.post(origin+'/api/admin/create',headers=admin,data={'type':'BAT','ref':'TEST','email':'test@example.test','phone':'0612345678','message':'Test fictif'},files={'pdf':('original.pdf',f,'application/pdf')},timeout=10)
        r.raise_for_status(); ident=r.json()['id']; invite=post('admin/list',admin).json()['items'][0]; client={'Origin':origin,'X-SignDoc':invite['link'].split('#')[1]}
        assert http.post(origin+'/api/client/original',headers=client,json={},timeout=10).status_code==403
        assert post('client/info',client).json()['phoneMask']=='****5678'
        assert http.post(origin+'/api/client/otp',headers=client,json={'phone':'0712345678'}).status_code==400
        post('client/otp',client)
        code=post('admin/list',admin).json()['items'][0]['testCode']
        verified=post('client/verify',client,{'code':code}).json(); client['X-Verification']=verified['session']; info=verified['info']
        assert post('client/original',client).content==pdf.read_bytes()
        post('client/sign',client,{'name':'Client Fictif','consent':info['consent'],'sha256':info['sha256']})
        signed=dest/'accord.pdf'; signed.write_bytes(post('client/signed',client).content)
        receipt=dest/'preuve.json'; receipt.write_bytes(post('client/receipt',client).content)
        assert b'33612345678' not in receipt.read_bytes()
        assert post('client/receipt',client).json()['evidence']['phoneSource']=='atelier'
        subprocess.run([exe,'verify-receipt',str(receipt),str(pdf),str(signed)],env=env,check=True)
        signed.write_bytes(signed.read_bytes()+b'alteration'); assert subprocess.run([exe,'verify-receipt',str(receipt),str(pdf),str(signed)],env=env).returncode!=0
        assert post('admin/list',admin).json()['items'][0]['status']=='Signée'
        cgv=dest/'CGV.pdf'; c=canvas.Canvas(str(cgv)); c.drawString(40,750,'CGV fictives pour test'); c.save()
        with pdf.open('rb') as f, cgv.open('rb') as g:
            r=http.post(origin+'/api/admin/create',headers=admin,data={'type':'DEVIS','ref':'DEV-TEST','email':'test@example.test','message':'Test fictif'},files={'pdf':('original.pdf',f,'application/pdf'),'terms':('CGV.pdf',g,'application/pdf')},timeout=10)
        r.raise_for_status(); ident=r.json()['id']
        invite=next(i for i in post('admin/list',admin).json()['items'] if i['id']==ident)
        client={'Origin':origin,'X-SignDoc':invite['link'].split('#')[1]}
        assert post('client/info',client).json()['phoneMask'] is None
        def otp(phone):
            return http.post(origin+'/api/client/otp',headers=client,json={'phone':phone}).status_code
        assert otp('')==otp('invalid')==400
        assert otp('0612345678')==200
        assert otp('0712345679')==429
        assert post('client/info',client).json()['retryMs']>0
        def current():
            return next(i for i in post('admin/list',admin).json()['items'] if i['id']==ident)
        old=current()['testCode']
        assert not current()['phone']
        with sqlite3.connect(env['SIGNDOC_DB']) as db:
            db.execute('UPDATE invitations SET requested=requested-61000 WHERE id=?',(ident,))
        assert otp('07 12 34 56 79')==200
        assert not current()['phone']
        if old!=current()['testCode']:
            assert http.post(origin+'/api/client/verify',headers=client,json={'code':old}).status_code==400
        code=next(i for i in post('admin/list',admin).json()['items'] if i['id']==ident)['testCode']
        verified=post('client/verify',client,{'code':code}).json(); client['X-Verification']=verified['session']; info=verified['info']
        assert current()['phone']=='+33712345679'
        assert post('client/info',{'Origin':origin,'X-SignDoc':client['X-SignDoc']}).json()['phoneMask']=='****5679'
        assert post('client/terms',client).content==cgv.read_bytes()
        data={'name':'Client Fictif','consent':info['consent'],'sha256':info['sha256']}
        assert http.post(origin+'/api/client/sign',headers=client,json=data,timeout=10).status_code==400
        data.update(terms_sha256=info['termsSha256'],terms_accepted=True)
        assert post('client/sign',client,data).json()['confirmationState']=='simulation'
        signed.write_bytes(post('client/signed',client).content); receipt.write_bytes(post('client/receipt',client).content)
        proof=post('client/receipt',client).json()['evidence']
        assert proof['phoneSource']=='signataire' and proof['phoneVerified'] and proof['phone']=='****5679'
        subprocess.run([exe,'verify-receipt',str(receipt),str(pdf),str(signed),str(cgv)],env=env,check=True)
        cgv.write_bytes(cgv.read_bytes()+b'alteration')
        assert subprocess.run([exe,'verify-receipt',str(receipt),str(pdf),str(signed),str(cgv)],env=env).returncode!=0
        print('HTTP DEVIS OK : CGV obligatoires, preuve avec empreinte, confirmation simulée')
        subprocess.run([exe,'backup',str(dest/'backup.sqlite')],env=env,check=True)
        print('HTTP OK : parcours complet, téléchargement, sceau, détection de modification, sauvegarde')
    finally:
        p.terminate(); p.wait(timeout=10)
