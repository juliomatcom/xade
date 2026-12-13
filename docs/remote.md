# Remote Relay

Remote Relay lets you watch and drive your Xade sessions from a phone or any browser on the same Wi-Fi. There is no cloud server and no account: the phone talks straight to your computer.

## Pair a phone

1. Connect the phone and the computer to the same Wi-Fi network.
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

- Everything stays on your local network. The connection is a direct WebRTC link with no STUN or TURN server, and Xade never contacts a server for it.
- The page on `xade.pro/web` is static. It runs in your phone's browser and only receives what your computer sends it over the local link.
- The link is encrypted, and the 4-digit code ties it to the QR code you scanned. Until you click Allow, Xade ignores everything the phone sends and sends it nothing.
- While a phone is connected the computer stays awake. Stopping sharing, closing Xade or the phone leaving ends the link.

## Platform notes

- **macOS** asks once to let Xade find devices on your local network. Allow it, or the phone cannot reach the computer.
- A firewall that blocks incoming UDP, or Wi-Fi with client isolation (some guest and office networks), stops the link. Xade says it could not reach the phone after 20 seconds.
- **iOS** pauses a page in the background. Keep the page open and the screen on; if it is suspended, scan the QR code again.
