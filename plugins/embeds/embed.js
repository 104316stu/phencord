// Runs in every frame of Discord's embed player before the page's own scripts.
// Port of Vencord's FixSpotifyEmbeds and BetterYouTubeEmbeds (GPL-3.0-or-later,
// Copyright (c) Vendicated and contributors). `script.rs` puts the settings in.
(() => {
    const volume = __SPOTIFY_VOLUME__;
    const fixBlockedEmbeds = __FIX_BLOCKED_EMBEDS__;
    const blockAds = __BLOCK_ADS__;

    if (volume !== null && location.href.startsWith("https://open.spotify.com/embed/")) {
        // Vencord patches Audio.prototype, but Spotify now plays through a <video> element
        const original = HTMLMediaElement.prototype.play;
        HTMLMediaElement.prototype.play = function () {
            this.volume = volume;
            return original.apply(this, arguments);
        };
    }

    const youtubeEmbed = /^https:\/\/www\.youtube(?:-nocookie)?\.com\/embed\//;
    const youtubeVideo = /^https:\/\/www\.youtube(?:-nocookie)?\.com\/embed\/[\w-]{11}(?:[?#]|$)/;
    if (blockAds && youtubeEmbed.test(location.href)) filterPlayer();
    if (fixBlockedEmbeds && youtubeVideo.test(location.href)) {
        addEventListener("load", recoverEmbed, { once: true });
    }

    function filterPlayer() {
        const playerUrl = `${location.origin}/youtubei/v1/player`;
        const adFields = ["adPlacements", "playerAds", "adSlots"];
        const readText = Response.prototype.text;
        const readJson = Response.prototype.json;
        const isPlayerResponse = url => url === playerUrl || url.startsWith(`${playerUrl}?`);

        function removeAds(data) {
            if (!data || typeof data !== "object") return false;
            let changed = false;
            for (const field of adFields) {
                if (Object.hasOwn(data, field)) {
                    delete data[field];
                    changed = true;
                }
            }
            return changed;
        }

        Response.prototype.text = async function () {
            const text = await readText.call(this);
            if (!isPlayerResponse(this.url)) return text;
            try {
                const data = JSON.parse(text);
                if (removeAds(data)) return JSON.stringify(data);
            } catch {
                // Let the player handle errors in the original response.
            }
            return text;
        };

        Response.prototype.json = async function () {
            const data = await readJson.call(this);
            if (isPlayerResponse(this.url)) removeAds(data);
            return data;
        };
    }

    function recoverEmbed() {
        const embed = window.ytcfg?.get("PLAYER_VARS")?.embedded_player_response;
        if (typeof embed !== "string") return;

        let playability;
        try {
            playability = JSON.parse(embed).previewPlayabilityStatus;
        } catch {
            return;
        }

        const identityDenied = playability?.errorCode === "PLAYABILITY_ERROR_CODE_EMBEDDER_IDENTITY_DENIED";
        if (location.hostname === "www.youtube-nocookie.com") {
            // Only right after the switch below, or this would reload forever
            if (identityDenied && document.referrer.startsWith("https://www.youtube.com/")) location.reload();
            return;
        }

        const interstitial = playability?.errorScreen?.playerInterstitialRenderer?.content?.interstitialViewModel;
        const embeddingBlocked =
            playability?.status === "UNPLAYABLE" && interstitial?.description?.content?.includes("feature=emb_err_woyt");
        if (identityDenied || embeddingBlocked) {
            const url = new URL(location.href);
            url.hostname = "www.youtube-nocookie.com";
            location.replace(url);
        }
    }
})();
