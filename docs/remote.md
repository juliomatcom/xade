# Remote Relay

Remote Relay lets you watch and drive your Xade sessions from a phone or any browser on the same local network (Wi-Fi or Ethernet). There is no cloud server and no account: the phone talks straight to your computer.

## Pair a phone

1. Connect the phone and the computer to the same local network, such as the same Wi-Fi.
2. In Xade, click the phone icon in the top bar (or open the app menu and choose **Remote Relay**), then click **Start sharing**.
3. Scan the QR code with the phone's camera and open the link. The page asks for nothing until you press **Connect to Xade**.
4. The phone shows a 4-digit code. Xade shows one too.
5. Click **Allow** in Xade only if both show the same digits. If the phone shows a different code, or none, click **Reject**.

If the link does not open the connection, copy the answer shown on the phone and paste it into Xade's **Or paste the answer** field, then click **Pair**.

The code expires after one minute; **New code** makes another. Pairing admits one phone at a time.

## What the phone can do

- List your open and recent sessions, Multi-Sessions included, and read their transcripts as they stream.
- Send a prompt, steer a running turn, and stop it.
- Approve or deny a permission request, or approve and turn Auto on. The desktop shows Auto on when the phone did.
- Resume a Multi-Session's paused broadcasts.

The phone never sees your settings, credentials or quota. Typed text and screenshots from Computer Use are not sent: the phone sees the same cleaned records the transcript stores.

## Privacy

- Pairing happens on your local network. After that the connection is a direct, encrypted peer-to-peer WebRTC link: no account, no signaling server and no relay. The only outside request is one STUN lookup to `stun.cloudflare.com:3478`, made by Xade when sharing starts and by the phone page, to learn each side's public address. It carries no session data, and no session data ever goes through any server.
- The page on `xade.pro/remote` is static. It runs in your phone's browser and only receives what your computer sends it over the peer-to-peer link.
- The link is encrypted, and the 4-digit code ties it to the QR code you scanned. Until you click Allow, Xade ignores everything the phone sends and sends it nothing.
- The QR code includes your computer's public address as well as its local one, plus a one-time token. It expires with the code, but do not share a picture of it.
- While a phone is connected the computer stays awake. Stopping sharing, closing Xade or the phone leaving ends the link.

## Away from your network

On the same local network (Wi-Fi or Ethernet) the phone connects with one tap. To use a session over mobile data (5G/4G), switch the phone to mobile data before scanning, then copy or share the answer into Xade Desktop. The two public addresses found through STUN let the devices reach each other through typical home routers. Strict networks (carrier-grade NAT, some office or hotel networks, symmetric NATs) block it, and there is no relay to fall back on. Switching networks mid-session ends the link; scan again to reconnect.

## Platform notes

- **macOS** asks once to let Xade find devices on your local network. Allow it, or the phone cannot reach the computer.
- A firewall that blocks incoming UDP, or Wi-Fi with client isolation (some guest and office networks), stops the link. Xade says it could not reach the phone after 20 seconds.
- **iOS** pauses a page in the background. Keep the page open and the screen on; if it is suspended, scan the QR code again.
