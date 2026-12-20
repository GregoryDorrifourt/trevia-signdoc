"""Optional UI smoke test (Python Playwright + Chromium + reportlab). Local only."""
import hashlib, os, re, secrets, subprocess, tempfile, time, urllib.request
from pathlib import Path
from playwright.sync_api import sync_playwright, expect
from reportlab.pdfgen import canvas

root = Path(__file__).resolve().parents[1]
origin = 'http://127.0.0.1:18080'
token = secrets.token_hex(32)
with tempfile.TemporaryDirectory() as tmp:
    pdf = Path(tmp) / 'fake.pdf'
    c = canvas.Canvas(str(pdf)); c.drawString(40, 750, 'Test fictif SignDoc'); c.save()
    env = dict(os.environ, SIGNDOC_ORIGIN=origin, SIGNDOC_MODE='simulation', SIGNDOC_ADMIN_HASH=hashlib.sha256(token.encode()).hexdigest(), SIGNDOC_KEY=secrets.token_hex(32), SIGNDOC_BIND='127.0.0.1:18080', SIGNDOC_DB=str(Path(tmp)/'test.sqlite'))
    p = subprocess.Popen([str(root/'target/debug/trevia-signdoc')], env=env)
    try:
        for _ in range(50):
            try:
                urllib.request.urlopen(origin+'/healthz', timeout=1).close(); break
            except OSError: time.sleep(.2)
        else: raise RuntimeError('Application indisponible')
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=os.environ.get('CHROMIUM_PATH'), args=['--no-sandbox'])
            ctx = browser.new_context(accept_downloads=True)
            admin = ctx.new_page(); client = ctx.new_page()
            errors = []
            for page in [admin, client]: page.on('pageerror', lambda e: errors.append(str(e)))
            admin.goto(origin+'/atelier'); admin.locator('#secret').fill(token); admin.get_by_role('button', name='Se connecter').click()
            terms = admin.locator('[name=terms]')
            terms.wait_for()
            assert terms.is_enabled() and terms.get_attribute('required') is not None
            admin.locator('[name=ref]').fill('BAT-TEST'); admin.locator('[name=type]').select_option('BAT')
            assert terms.is_hidden() and terms.is_disabled()
            admin.locator('[name=email]').fill('test@example.test'); admin.locator('[name=phone]').fill('0612345678'); admin.locator('[name=pdf]').set_input_files(str(pdf)); admin.get_by_role('button', name='Créer l’invitation').click()
            admin.get_by_text('Invitation créée.', exact=False).wait_for()
            admin.get_by_text('Aperçu du mail', exact=True).click()
            preview = admin.frame_locator('.mail-preview')
            expect(preview.locator('h1')).to_have_text('Votre bon à tirer à valider')
            expect(preview.locator('img')).to_have_attribute('alt', 'Trevia Lab')
            link = admin.get_by_role('link', name='Ouvrir le lien')
            expect(preview.get_by_role('link', name='Accéder au document')).to_have_attribute('href', link.get_attribute('href'))
            client.set_viewport_size({'width': 375, 'height': 750})
            client.goto(link.get_attribute('href'))
            send = client.locator('#send')
            verify = client.get_by_role('button', name='Vérifier le code')
            field = client.locator('#code')
            notice = client.locator('#notice')
            timer = client.locator('#countdown')
            expect(send).to_be_enabled()
            expect(send).to_have_class('secondary')
            expect(verify).to_be_disabled()
            expect(field).to_have_attribute('autocomplete', 'one-time-code')
            expect(field).to_have_attribute('inputmode', 'numeric')
            def during_send(route):
                assert send.is_disabled() and verify.is_disabled()
                route.continue_()
            client.route('**/api/client/otp', during_send)
            send.click()
            expect(notice).to_have_attribute('data-kind','success')
            expect(timer).to_contain_text(re.compile(r'0[01]:[0-5][0-9]'))
            expect(send).to_be_disabled()
            client.reload()
            expect(timer).to_contain_text('nouveau code')
            expect(notice).to_have_attribute('data-kind','info')
            expect(send).to_be_disabled()
            assert client.evaluate('document.documentElement.scrollWidth <= window.innerWidth')
            for invalid in ['', '12345', '01234a']:
                field.fill(invalid)
                expect(verify).to_be_disabled()
            admin.locator('#refresh').click()
            code = admin.get_by_text(re.compile(r'Code test : \d{6}'))
            code.wait_for()
            actual = code.inner_text().split(': ')[1]
            field.fill('000001' if actual == '000000' else '000000')
            expect(verify).to_be_enabled()
            verify.click()
            expect(notice).to_have_text('Le code saisi est incorrect.')
            expect(notice).to_have_attribute('data-kind','error')
            expect(send).to_be_disabled()
            # Simulate the passage of time on the client only. The server still enforces the delay.
            client.clock.install()
            client.reload()
            expect(timer).to_contain_text('nouveau code')
            client.clock.fast_forward(61000)
            expect(send).to_be_enabled()
            send.click()
            expect(timer).to_contain_text('nouveau code')
            expect(notice).to_have_attribute('data-kind','info')
            client.clock.fast_forward(301000)
            expect(notice).to_have_attribute('data-kind','warning')
            expect(notice).to_contain_text('expiré')
            expect(verify).to_be_disabled()
            client.reload()
            expect(timer).to_contain_text('nouveau code')
            ctx.grant_permissions(['clipboard-read','clipboard-write'], origin=origin)
            client.evaluate('(value) => navigator.clipboard.writeText(value)', actual)
            field.focus()
            field.press('ControlOrMeta+v')
            expect(field).to_have_value(actual)
            expect(verify).to_be_enabled()
            verify.click()
            client.locator('#docTitle').wait_for(); assert 'BAT-TEST' in client.locator('#docTitle').inner_text(); client.locator('#fullname').fill('Client Fictif'); client.locator('#agree').check(); client.locator('#signButton').click()
            client.locator('#done').wait_for();
            for button in ['#signedPdf','#receipt']:
                with client.expect_download() as download: client.locator(button).click()
                assert download.value.failure() is None
            admin.locator('#refresh').click(); admin.get_by_text('Signée', exact=True).wait_for(); assert not errors, errors
            browser.close()
            print('UI OK : login, création, OTP, consentement, PDF annoté, preuve, statut')
    finally:
        p.terminate(); p.wait(timeout=10)
