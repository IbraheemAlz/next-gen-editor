/**
 * Hand a file to the user: a `Blob` behind an anchor click. Shared by the
 * File menu's saves and exports and by the print flow's last resort.
 */
export function downloadBlob(blob: Blob, filename: string): void {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    /* Defer revoke so Safari has time to start the download. */
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function triggerDownload(bytes: Uint8Array, mime: string, filename: string): void {
    downloadBlob(new Blob([bytes as BlobPart], { type: mime }), filename);
}
