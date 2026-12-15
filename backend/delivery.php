<?php
declare(strict_types=1);

function sendMail(array $smtp, array $row, string $url): void {
    $from = $smtp['from'];
    if (!filter_var($from, FILTER_VALIDATE_EMAIL) || !preg_match('/^[a-z0-9.-]+$/iD', $smtp['host'])) {
        throw new RuntimeException();
    }
    $title = 'Trevia Lab · '.$row['kind'].' '.$row['ref'].' à signer';
    $body = $row['message']."\r\n\r\n".$url."\r\n\r\nTREVIA LAB\r\nObjets personnalisés · Cadeaux d’entreprise\r\n06 49 50 80 97\r\nhttps://www.trevialab.fr";
    $headers = [
        'Date: '.date(DATE_RFC2822), "From: Trevia Lab <$from>", 'To: <'.$row['email'].'>',
        'Subject: '.mb_encode_mimeheader($title, 'UTF-8', 'B', "\r\n"),
        'MIME-Version: 1.0', 'Content-Type: text/plain; charset=UTF-8', 'Content-Transfer-Encoding: base64'
    ];
    $stream = fopen('php://temp', 'w+');
    fwrite($stream, implode("\r\n", $headers)."\r\n\r\n".chunk_split(base64_encode($body)));
    rewind($stream);
    $curl = curl_init('smtps://'.$smtp['host'].':465');
    curl_setopt_array($curl, [
        CURLOPT_USERNAME=>$smtp['login'], CURLOPT_PASSWORD=>$smtp['password'],
        CURLOPT_MAIL_FROM=>"<$from>", CURLOPT_MAIL_RCPT=>['<'.$row['email'].'>'],
        CURLOPT_UPLOAD=>true, CURLOPT_INFILE=>$stream, CURLOPT_TIMEOUT=>12, CURLOPT_RETURNTRANSFER=>true
    ]);
    if (curl_exec($curl) === false) throw new RuntimeException();
}

function sendSms(array $sms, string $phone, string $code): void {
    $url = 'https://eu.api.ovh.com/1.0/sms/'.rawurlencode($sms['service']).'/jobs';
    $body = json_encode([
        'receivers'=>[$phone], 'sender'=>$sms['sender'], 'noStopClause'=>true,
        'message'=>"Trevia Lab - Votre code de signature : $code. Valable 5 minutes. Ne le partagez pas."
    ], JSON_THROW_ON_ERROR);
    $time = time();
    $sig = '$1$'.sha1(implode('+', [$sms['secret'], $sms['consumer'], 'POST', $url, $body, $time]));
    $curl = curl_init($url);
    curl_setopt_array($curl, [
        CURLOPT_POSTFIELDS=>$body, CURLOPT_RETURNTRANSFER=>true, CURLOPT_TIMEOUT=>10,
        CURLOPT_HTTPHEADER=>['Content-Type: application/json', 'X-Ovh-Application: '.$sms['app'],
            'X-Ovh-Consumer: '.$sms['consumer'], 'X-Ovh-Timestamp: '.$time, 'X-Ovh-Signature: '.$sig]
    ]);
    $result = json_decode((string)curl_exec($curl), true);
    if (curl_getinfo($curl, CURLINFO_HTTP_CODE) !== 200 || empty($result['ids']) || !empty($result['invalidReceivers'])) {
        throw new RuntimeException();
    }
}
