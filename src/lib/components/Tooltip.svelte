<script lang="ts">
	let {
		text,
		children,
		width = undefined
	}: { text: any; children: any; width?: string | number } = $props();
	let visible = $state(false);

	const tooltipWidth = $derived(
		width == undefined ? undefined : typeof width === 'number' ? `${width}px` : width
	);

	function handleMouseEnter() {
		visible = true;
	}

	function handleMouseLeave() {
		visible = false;
	}
</script>

<span onmouseenter={handleMouseEnter} onmouseleave={handleMouseLeave} role="tooltip">
	{@render text()}

	{#if visible}
		<div
			class="bg-bg pointer-events-none absolute z-10 px-3 py-2 break-words whitespace-normal"
			style:width={tooltipWidth}
		>
			{@render children()}
		</div>
	{/if}
</span>
