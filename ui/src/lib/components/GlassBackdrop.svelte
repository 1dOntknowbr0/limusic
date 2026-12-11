<script lang="ts">
	// The window's background: a heavily blurred copy of what is playing. While a music video is
	// moving it follows the video's frames (a 48x27 sample taken ~8 times a second, which the
	// browser scales up and softens: next to no work); otherwise it shows the cover. It sits behind
	// everything in the app shell, so the sidebar, the player bar and the panels can be glass.
	// Turn it off from custom.css with `#glass-bg { display: none }`.
	import { playback } from '$lib/player.svelte';
	import { thumb } from '$lib/thumb';
	import { video, view, videoElement } from '$lib/video.svelte';

	let canvas: HTMLCanvasElement;
	/** A video frame is on the canvas and current, so it shows instead of the cover. */
	let live = $state(false);

	/** While mpv draws the picture under the page (Linux), its hole is cut out of this layer. */
	const clip = $derived.by(() => {
		const h = video.hole;
		if (!h) return 'none';
		const r = h.x + h.w;
		const b = h.y + h.h;
		return `polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${h.x}px ${h.y}px, ${r}px ${h.y}px, ${r}px ${b}px, ${h.x}px ${b}px, ${h.x}px ${h.y}px)`;
	});

	const art = $derived(playback.now?.thumbnail ? thumb(playback.now.thumbnail, 160) : null);

	$effect(() => {
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		const timer = setInterval(() => {
			if (!view.visible || document.hidden) return;
			const v = videoElement();
			if (!v || v.paused || v.readyState < 2 || !v.videoWidth) {
				if (live) live = false;
				return;
			}
			try {
				ctx.drawImage(v, 0, 0, canvas.width, canvas.height);
				if (!live) live = true;
			} catch {
				if (live) live = false;
			}
		}, 125);
		return () => clearInterval(timer);
	});

	// A new track starts on its cover, whatever the last video left on the canvas.
	$effect(() => {
		playback.now?.videoId;
		video.url;
		live = false;
	});
</script>

<div id="glass-bg" aria-hidden="true" style="clip-path:{clip}">
	{#if art}
		<img src={art} alt="" class="layer" style="opacity:{live ? 0 : 1}" />
	{/if}
	<canvas bind:this={canvas} width="48" height="27" class="layer" style="opacity:{live ? 1 : 0}"
	></canvas>
	<div class="dim"></div>
</div>

<style>
	#glass-bg {
		position: absolute;
		inset: 0;
		z-index: -1;
		overflow: hidden;
		pointer-events: none;
	}
	.layer {
		position: absolute;
		inset: -8%;
		width: 116%;
		height: 116%;
		object-fit: cover;
		filter: blur(var(--glass-bg-blur, 40px)) saturate(var(--glass-bg-saturate, 1.5));
		transition: opacity 0.7s ease;
	}
	.dim {
		position: absolute;
		inset: 0;
		background: rgb(0 0 0 / var(--glass-bg-dim, 0.45));
	}
</style>
